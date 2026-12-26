//! A local app-server belongs to the Codex home, not to a checkout or a window.
//! The launch lock covers discovery, protocol initialization and publication.
use super::{websocket, CodexConnection, CodexError, CodexProvider, Project};
use rustix::process::{getpgid, kill_process, Pid, Signal};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    net::{Ipv4Addr, TcpListener},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant, SystemTime},
};
use uuid::Uuid;

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Deserialize, Serialize, PartialEq)]
struct Executable {
    path: PathBuf,
    modified: SystemTime,
    inode: u64,
    version: String,
}

impl Executable {
    fn identify(path: &Path) -> io::Result<Self> {
        let metadata = path.metadata()?;
        // A package manager can replace the binary behind an unchanged shim.
        let output = Command::new(path)
            .env("PATH", crate::executable::path(path))
            .arg("--version")
            .output()?;
        Ok(Self {
            path: path.canonicalize()?,
            modified: metadata.modified()?,
            inode: metadata.ino(),
            version: String::from_utf8_lossy(&output.stdout).trim().into(),
        })
    }
}

#[derive(Deserialize, Serialize)]
struct Server {
    pid: i32,
    port: u16,
    token: Uuid,
    executable: Executable,
}

impl Server {
    fn url(&self) -> String {
        format!("ws://127.0.0.1:{}", self.port)
    }

    fn arguments(&self) -> [String; 7] {
        [
            "app-server".into(),
            "--listen".into(),
            self.url(),
            "--ws-auth".into(),
            "capability-token".into(),
            "--ws-token-sha256".into(),
            digest(self.token.to_string().as_bytes()),
        ]
    }

    // A PID alone can be recycled. Check the private process group and this
    // particular launch's endpoint and random token digest before trusting it.
    fn process(&self) -> Option<Pid> {
        if self.pid <= 1 {
            return None;
        }
        let pid = Pid::from_raw(self.pid)?;
        if self.port == 0 || getpgid(Some(pid)).ok()? != pid {
            return None;
        }
        #[cfg(target_os = "linux")]
        let args = fs::read_to_string(format!("/proc/{}/cmdline", self.pid))
            .ok()?
            .replace('\0', " ");
        #[cfg(not(target_os = "linux"))]
        let args = String::from_utf8(
            Command::new("/bin/ps")
                .args(["-ww", "-p", &self.pid.to_string(), "-o", "args="])
                .output()
                .ok()?
                .stdout,
        )
        .ok()?;
        args.trim_end()
            .ends_with(&format!(" {}", self.arguments().join(" ")))
            .then_some(pid)
    }

    fn read(path: &Path) -> io::Result<Option<Self>> {
        let meta = match path.symlink_metadata() {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        if !meta.is_file()
            || meta.uid() != rustix::process::geteuid().as_raw()
            || meta.mode() & 0o077 != 0
        {
            return Ok(None);
        }
        Ok(serde_json::from_slice::<Self>(&fs::read(path)?)
            .ok()
            .filter(|s| s.process().is_some()))
    }

    fn publish(&self, path: &Path) -> io::Result<()> {
        // NamedTempFile creates the file with mode 0600 before any secret is written.
        let file = tempfile::NamedTempFile::new_in(path.parent().expect("runtime directory"))?;
        serde_json::to_writer(&file, self)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }

    fn attach(
        &self,
        provider: &CodexProvider,
        project: &Project,
        live: Arc<AtomicBool>,
    ) -> Result<Arc<CodexConnection>, CodexError> {
        let (writer, reader) = websocket::local(&self.url(), &self.token.to_string(), live)?;
        provider.initialize(project, Arc::new(AtomicBool::new(true)), writer, reader)
    }

    fn reconnect(
        &self,
        provider: &CodexProvider,
        project: &Project,
        live: &Arc<AtomicBool>,
    ) -> Result<Arc<CodexConnection>, CodexError> {
        // A single socket can fail while the server is still running a turn.
        match self.attach(provider, project, live.clone()) {
            Err(_) if live.load(Ordering::Acquire) && self.process().is_some() => {
                self.attach(provider, project, live.clone())
            }
            result => result,
        }
    }

    fn retire_idle(&self) -> io::Result<()> {
        if let Some(pid) = self.process() {
            kill_process(pid, Signal::TERM)?;
            let deadline = Instant::now() + Duration::from_secs(5);
            while self.process().is_some() {
                if Instant::now() >= deadline {
                    return Err(io::Error::other(
                        "Codex is still draining the previous server",
                    ));
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
        Ok(())
    }
}

impl CodexProvider {
    pub(super) fn server_path(&self) -> io::Result<PathBuf> {
        #[cfg(test)]
        let root = self
            .inner
            .servers
            .directory
            .get_or_init(|| tempfile::tempdir().unwrap())
            .path()
            .join("codex");
        #[cfg(not(test))]
        let root = {
            let home = std::env::home_dir()
                .ok_or_else(|| io::Error::other("No home directory for Codex runtime state"))?;
            let mut root = home.join(".caelum/codex");
            if let Some(custom) = std::env::var_os("CODEX_HOME").filter(|s| !s.is_empty()) {
                let custom = Path::new(&custom).canonicalize()?;
                if home.join(".codex").canonicalize().as_ref().ok() != Some(&custom) {
                    root.push(digest(custom.as_os_str().as_encoded_bytes()));
                }
            }
            root
        };
        Ok(root.join("server.json"))
    }

    pub(super) fn connect_local(
        &self,
        project: &Project,
        executable: &Path,
        live: Arc<AtomicBool>,
    ) -> Result<Arc<CodexConnection>, CodexError> {
        let fingerprint = Executable::identify(executable)?;
        let path = self.server_path()?;
        let directory = path.parent().expect("runtime directory");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(directory)?;
        let meta = directory.symlink_metadata()?;
        if !meta.is_dir()
            || meta.uid() != rustix::process::geteuid().as_raw()
            || meta.mode() & 0o077 != 0
        {
            return Err(io::Error::other("Codex runtime directory must be private").into());
        }
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .mode(0o600)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        if let Some(server) = Server::read(&path)? {
            if let Ok(connection) = server.reconnect(self, project, &live) {
                // A checkout-scoped thread/list cannot prove a shared server idle.
                // An incomplete snapshot is not permission to interrupt another project.
                let loaded =
                    (fingerprint != server.executable).then(|| connection.loaded_threads());
                if matches!(&loaded, Some(Ok(threads)) if threads.iter().all(super::threads::is_idle))
                {
                    connection.close();
                    server.retire_idle()?;
                } else {
                    drop(lock);
                    // CLI commands only join their explicitly selected session.
                    // Listing sessions must not answer another client's questions.
                    if self.inner.questions.enabled() {
                        let loaded = loaded.unwrap_or_else(|| connection.loaded_threads()).ok();
                        if let Err(e) = Self::resubscribe(project, &connection, loaded) {
                            connection.close();
                            return Err(e);
                        }
                    }
                    return Ok(connection);
                }
            }
        }
        if !live.load(Ordering::Acquire) {
            return Err(CodexError::Closed);
        }
        self.launch(project, executable, fingerprint, live, &path)
    }

    // Prevent an idle upgrade between the last thread/read and a concurrent
    // turn/start. Concurrent submissions only hold a shared lock until accepted.
    pub(super) fn guard_turn_start(&self) -> io::Result<Option<fs::File>> {
        if self.inner.remote.is_some() {
            return Ok(None);
        }
        let lock = fs::File::open(self.server_path()?.with_extension("lock"))?;
        lock.lock_shared()?;
        Ok(Some(lock))
    }

    fn launch(
        &self,
        project: &Project,
        executable: &Path,
        fingerprint: Executable,
        live: Arc<AtomicBool>,
        path: &Path,
    ) -> Result<Arc<CodexConnection>, CodexError> {
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
            .local_addr()?
            .port();
        let mut server = Server {
            pid: 0,
            port,
            token: Uuid::new_v4(),
            executable: fingerprint,
        };
        let mut child = Command::new(executable)
            .env("PATH", crate::executable::path(executable))
            .args(server.arguments())
            .current_dir(path.parent().expect("runtime directory"))
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|source| CodexError::StartServer {
                executable: executable.into(),
                source,
            })?;
        server.pid = child.id() as i32;
        let deadline = Instant::now() + Duration::from_secs(15);
        let started = (|| loop {
            if !live.load(Ordering::Acquire) {
                return Err(CodexError::Closed);
            }
            if let Some(status) = child.try_wait()? {
                return Err(CodexError::Transport(format!(
                    "Codex app-server exited during startup ({status})"
                )));
            }
            match websocket::local(&server.url(), &server.token.to_string(), live.clone()) {
                Ok((writer, reader)) => {
                    let connection =
                        self.initialize(project, Arc::new(AtomicBool::new(true)), writer, reader)?;
                    if let Err(error) = server.publish(path) {
                        connection.close();
                        return Err(error.into());
                    }
                    return Ok(connection);
                }
                Err(error) if Instant::now() >= deadline => return Err(error),
                Err(_) => thread::sleep(Duration::from_millis(40)),
            }
        })();
        if started.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        } else {
            // Only reap exits while Caelum is alive. No owner may kill this
            // process on provider shutdown or when ProcessRegistry is dropped.
            #[cfg(not(test))]
            thread::spawn(move || {
                let _ = child.wait();
            });
            #[cfg(test)]
            self.inner.servers.children.lock().unwrap().push(child);
        }
        started
    }

    // A worktree can still be busy after a restart, before any of its sessions
    // have been opened here. Never launch a server just to check for removal.
    pub(super) fn detached_turn_in(
        &self,
        checkout: &Path,
        connection: Option<Arc<CodexConnection>>,
    ) -> Result<bool, CodexError> {
        let threads = if let Some(connection) = connection {
            connection.loaded_threads()?
        } else {
            let Some(server) = Server::read(&self.server_path()?)? else {
                return Ok(false);
            };
            let probe = server.attach(
                self,
                &self.project(checkout)?,
                Arc::new(AtomicBool::new(true)),
            )?;
            let threads = probe.loaded_threads();
            probe.close();
            threads?
        };
        Ok(threads.iter().any(|t| {
            t["status"]["type"] == "active"
                && t["cwd"]
                    .as_str()
                    .is_some_and(|cwd| Path::new(cwd).starts_with(checkout))
        }))
    }
}

impl CodexConnection {
    fn loaded_threads(&self) -> Result<Vec<Value>, CodexError> {
        let mut threads = Vec::new();
        let mut cursor = Value::Null;
        let mut seen = std::collections::HashSet::new();
        loop {
            let page = self.request(
                "thread/loaded/list",
                json!({"cursor": cursor, "limit": 100}),
            )?;
            let ids = page["data"]
                .as_array()
                .ok_or_else(|| CodexError::Protocol("Invalid loaded thread list".into()))?;
            for id in ids {
                let mut response = self.request("thread/read", json!({"threadId": id}))?;
                if !id.is_string() || response["thread"]["id"] != *id {
                    return Err(CodexError::ThreadNotInProject);
                }
                threads.push(response["thread"].take());
            }
            let next = &page["nextCursor"];
            if next.is_null() {
                return Ok(threads);
            }
            if !next.is_string() || !seen.insert(next.clone()) {
                return Err(CodexError::Protocol("Invalid loaded thread cursor".into()));
            }
            cursor = next.clone();
        }
    }
}

#[cfg(test)]
#[derive(Default)]
pub(super) struct TestServers {
    pub directory: std::sync::OnceLock<tempfile::TempDir>,
    children: std::sync::Mutex<Vec<std::process::Child>>,
}

#[cfg(test)]
impl Drop for TestServers {
    fn drop(&mut self) {
        for child in self.children.get_mut().unwrap_or_else(|e| e.into_inner()) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

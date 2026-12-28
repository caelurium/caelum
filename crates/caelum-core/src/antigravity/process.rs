use super::{
    lock, AcpConnection, AntigravityError, AntigravityProvider, Connection, ProcessId,
    ProcessRegistry,
};
use std::{
    io::{self, Read},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio},
    sync::{atomic::Ordering, mpsc},
    thread,
    time::{Duration, Instant},
};

fn spawn(command: &mut Command) -> io::Result<Child> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.spawn()
}

#[derive(Clone, Copy)]
pub(super) struct Process {
    pub(super) id: ProcessId,
    #[cfg(unix)]
    group: i32,
}

impl Process {
    pub(super) fn launch(
        executable: &Path,
        processes: &ProcessRegistry,
    ) -> Result<(Self, tempfile::TempDir, ChildStdin, ChildStdout), AntigravityError> {
        // No project's instructions should reach another checkout's worker.
        let dir = tempfile::Builder::new()
            .prefix("caelum-antigravity-acp-")
            .tempdir()
            .map_err(|e| {
                AntigravityError::Launch(format!("Could not prepare ACP launch directory: {e}"))
            })?;
        let mut child = spawn(
            Command::new(executable)
                .args(["acp", "--stdio", "--process-per-session"])
                .current_dir(dir.path())
                .env("PATH", crate::executable::path(executable))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null()),
        )
        .map_err(|e| {
            AntigravityError::Launch(format!(
                "Could not launch `{}` acp --stdio --process-per-session: {e}",
                executable.display()
            ))
        })?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        Ok((Self::register(processes, child)?, dir, stdin, stdout))
    }

    fn register(processes: &ProcessRegistry, child: Child) -> Result<Self, AntigravityError> {
        Ok(Self {
            #[cfg(unix)]
            group: child.id() as i32,
            id: processes
                .register(child)
                .map_err(|e| AntigravityError::Launch(e.to_string()))?,
        })
    }

    pub(super) fn terminate(self, processes: &ProcessRegistry) {
        // A stuck front-end may still own --process-per-session workers.
        #[cfg(unix)]
        if let Some(group) = rustix::process::Pid::from_raw(self.group) {
            let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
        }
        let _ = processes.terminate(self.id);
    }
}

impl AcpConnection {
    // agy 1.6.4's CLI server and /detach do not own stdio prompts.
    // EOF lets agy flush history and stop workers before registry teardown.
    pub(super) fn close(&self, processes: &ProcessRegistry) {
        if !self.alive.swap(false, Ordering::AcqRel) {
            return;
        }
        self.writer.close();
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            match processes.try_wait_one(self.process.id) {
                Ok(Some(_)) => return,
                Ok(None) => thread::sleep(Duration::from_millis(10)),
                Err(_) => return,
            }
        }
        self.process.terminate(processes);
    }
}

impl AntigravityProvider {
    /// Keep short-lived CLI reports cancellable even if agy hangs at startup,
    /// before its own print timeout takes effect.
    pub(super) fn print_output(&self, command: &mut Command) -> Result<Output, AntigravityError> {
        if matches!(*lock(&self.inner.connection), Connection::Closed) {
            return Err(AntigravityError::ConnectionClosed);
        }
        command
            .args(["--no-server", "--print-timeout", "30s"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = spawn(command).map_err(|e| AntigravityError::Launch(e.to_string()))?;
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");
        let processes = &self.inner.processes;
        let process = Process::register(processes, child)?;
        let stdout = capture(stdout);
        let stderr = capture(stderr);
        let deadline = Instant::now() + Duration::from_secs(35);
        let status = loop {
            match processes.try_wait_one(process.id) {
                Ok(Some(status)) => break status,
                Err(_) => return Err(AntigravityError::ConnectionClosed),
                Ok(None) => {}
            }
            if matches!(*lock(&self.inner.connection), Connection::Closed) {
                process.terminate(processes);
                return Err(AntigravityError::ConnectionClosed);
            }
            if Instant::now() >= deadline {
                process.terminate(processes);
                return Err(AntigravityError::RequestTimedOut("agy --print".into()));
            }
            thread::sleep(Duration::from_millis(20));
        };
        Ok(Output {
            status,
            stdout: stdout()?,
            stderr: stderr()?,
        })
    }
}

fn capture(
    mut pipe: impl Read + Send + 'static,
) -> impl FnOnce() -> Result<Vec<u8>, AntigravityError> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = tx.send(pipe.read_to_end(&mut bytes).map(|_| bytes));
    });
    move || {
        rx.recv_timeout(Duration::from_secs(1))
            .map_err(|_| {
                AntigravityError::Transport("Antigravity print stream did not close".into())
            })?
            .map_err(|e| AntigravityError::Transport(e.to_string()))
    }
}

//! One persistent local shell in a real PTY, rendered through a vt100 screen.
//!
//! Output is parsed off the UI thread into a bounded screen; the desktop only
//! locks it to read cells and modes. Input is queued to a writer thread so a
//! slow foreground job cannot block the frame loop.
use std::{
    ffi::OsStr,
    io::{Read, Write},
    num::NonZeroU16,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use rune::Waker;

use super::shell;

#[cfg(test)]
mod tests;

/// Keep the parser's memory bounded even when a command floods the terminal.
pub(crate) const SCROLLBACK: usize = 1_000;
pub(crate) const MAX_COLS: u16 = 240;
pub(crate) const MAX_ROWS: u16 = 80;
const READ_BYTES: usize = 8 * 1024;
const READER_WAIT: Duration = Duration::from_millis(250);

/// A local checkout shell or an explicit, verified SSH command.
pub(crate) struct Spawn(CommandBuilder);

impl Spawn {
    fn new(command: CommandBuilder) -> Self {
        Self(command)
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
    }

    /// A transport command with no local working directory. The caller must
    /// supply a verified remote checkout in the argv; nothing is inferred here.
    pub(crate) fn detached(
        program: impl AsRef<OsStr>,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
    ) -> Self {
        let mut command = CommandBuilder::new(program);
        command.args(args);
        Self::new(command)
    }

    pub(crate) fn local_shell(cwd: impl AsRef<Path>) -> Self {
        let inherited = std::env::var_os("SHELL");
        let account = shell::account_login_shell();
        Self::local_shell_with(cwd, inherited.as_deref(), account.as_deref())
    }

    fn local_shell_with(
        cwd: impl AsRef<Path>,
        inherited: Option<&OsStr>,
        account: Option<&OsStr>,
    ) -> Self {
        let program = shell::local_shell(inherited, account);

        // macOS GUI apps start with launchd's PATH. Let portable-pty invoke
        // the account's login shell (-argv0) so it reads its own profile. The
        // explicit SHELL keeps a launcher's value out of that lookup, and other
        // Unix systems keep their existing explicit, non-login argv.
        #[cfg(target_os = "macos")]
        let mut command = CommandBuilder::new_default_prog();
        #[cfg(not(target_os = "macos"))]
        let mut command = CommandBuilder::new(&program);
        #[cfg(unix)]
        command.env("SHELL", &program);
        command.cwd(cwd.as_ref());
        Self::new(command).env("TERM_PROGRAM", "Caelum")
    }

    fn env(mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> Self {
        self.0.env(key, value);
        self
    }
}

/// The reader and UI share one parser. Publish the history bound with every
/// output/resize revision so wheel events never wait for the parser lock.
struct Output {
    parser: Mutex<vt100::Parser>,
    scrollback: AtomicUsize,
    revision: AtomicU64,
    eof: AtomicBool,
}

impl Output {
    fn new(cols: u16, rows: u16, bytes: &[u8]) -> Self {
        let mut parser = vt100::Parser::new(
            NonZeroU16::new(rows.clamp(2, MAX_ROWS)).unwrap(),
            NonZeroU16::new(cols.clamp(2, MAX_COLS)).unwrap(),
            SCROLLBACK,
        );
        parser.process(bytes);
        Self {
            scrollback: AtomicUsize::new(parser.screen().scrollback_len()),
            parser: Mutex::new(parser),
            revision: AtomicU64::new(0),
            eof: AtomicBool::new(false),
        }
    }

    fn changed(&self, parser: &vt100::Parser) {
        self.scrollback
            .store(parser.screen().scrollback_len(), Ordering::Relaxed);
        self.revision.fetch_add(1, Ordering::Release);
    }
}

pub(crate) struct PtySession {
    output: Arc<Output>,
    writer: Option<Sender<Vec<u8>>>,
    master: Option<Box<dyn MasterPty + Send>>,
    child: Option<Box<dyn portable_pty::Child + Send + Sync>>,
    process_id: Option<u32>,
    reader: Option<JoinHandle<()>>,
    writer_thread: Option<JoinHandle<()>>,
    closed: bool,
}

impl PtySession {
    pub(crate) fn spawn(Spawn(command): Spawn, size: PtySize, wake: Waker) -> Result<Self, String> {
        let program = command.get_argv().first();
        if program.is_some_and(|p| p.is_empty()) {
            return Err("The terminal shell is empty.".into());
        }
        if command
            .get_cwd()
            .is_some_and(|cwd| !Path::new(cwd).is_dir())
        {
            return Err("The checkout directory is not available.".into());
        }
        let cols = size.cols.clamp(2, MAX_COLS);
        let rows = size.rows.clamp(2, MAX_ROWS);
        let pair = native_pty_system()
            .openpty(PtySize { cols, rows, ..size })
            .map_err(|error| format!("Could not open a terminal: {error}"))?;
        let started = program.map_or_else(
            || "the login shell".into(),
            |p| p.to_string_lossy().into_owned(),
        );
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|error| format!("Could not start {started}: {error}"))?;
        drop(pair.slave);
        let process_id = child.process_id();
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|error| format!("Could not read the terminal: {error}"))?;
        let mut writer = pair
            .master
            .take_writer()
            .map_err(|error| format!("Could not write to the terminal: {error}"))?;

        let output = Arc::new(Output::new(cols, rows, &[]));
        let shared = Arc::clone(&output);
        let reader_thread = thread::Builder::new()
            .name("caelum-terminal-reader".into())
            .spawn(move || {
                let mut buffer = [0u8; READ_BYTES];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(read) => {
                            if let Ok(mut parser) = shared.parser.lock() {
                                parser.process(&buffer[..read]);
                                shared.changed(&parser);
                            }
                            wake();
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
                shared.eof.store(true, Ordering::Release);
                shared.revision.fetch_add(1, Ordering::Release);
                wake();
            })
            .map_err(|error| format!("Could not start the terminal reader: {error}"))?;

        let (input, receiver) = mpsc::channel::<Vec<u8>>();
        let writer_thread = thread::Builder::new()
            .name("caelum-terminal-writer".into())
            .spawn(move || {
                for bytes in receiver {
                    if writer.write_all(&bytes).is_err() || writer.flush().is_err() {
                        break;
                    }
                }
            })
            .map_err(|error| format!("Could not start the terminal writer: {error}"))?;

        Ok(Self {
            output,
            writer: Some(input),
            master: Some(pair.master),
            child: Some(child),
            process_id,
            reader: Some(reader_thread),
            writer_thread: Some(writer_thread),
            closed: false,
        })
    }

    /// A static, parsed screen for previews, with no child process or threads.
    pub(crate) fn fixture(cols: u16, rows: u16, bytes: &[u8]) -> Self {
        Self {
            output: Arc::new(Output::new(cols, rows, bytes)),
            writer: None,
            master: None,
            child: None,
            process_id: None,
            reader: None,
            writer_thread: None,
            closed: false,
        }
    }

    pub(crate) fn parser(&self) -> std::sync::MutexGuard<'_, vt100::Parser> {
        self.output
            .parser
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// Monotonic output/resize revision; the desktop polls this so a waker
    /// alone repaints an otherwise unchanged view.
    pub(crate) fn revision(&self) -> u64 {
        self.output.revision.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn process_id(&self) -> Option<u32> {
        self.process_id
    }

    pub(crate) fn scrollback_len(&self) -> usize {
        self.output.scrollback.load(Ordering::Relaxed)
    }

    pub(crate) fn child_exited(&mut self) -> bool {
        self.child
            .as_mut()
            .is_none_or(|child| child.try_wait().ok().flatten().is_some())
    }

    fn foreground_group(&self) -> Option<i32> {
        #[cfg(unix)]
        {
            self.master
                .as_ref()
                .and_then(|master| master.process_group_leader())
                .filter(|group| *group > 0)
        }
        #[cfg(not(unix))]
        {
            None
        }
    }

    pub(crate) fn is_running(&self) -> bool {
        self.writer.is_some() && !self.has_exited()
    }

    pub(crate) fn has_exited(&self) -> bool {
        self.output.eof.load(Ordering::Acquire)
    }

    pub(crate) fn write(&self, bytes: Vec<u8>) -> bool {
        self.writer
            .as_ref()
            .is_some_and(|input| input.send(bytes).is_ok())
    }

    pub(crate) fn paste(&self, text: &str) -> bool {
        let bracketed = self.parser().screen().bracketed_paste();
        self.write(paste_bytes(text, bracketed))
    }

    pub(crate) fn resize(&self, size: PtySize) {
        let cols = size.cols.clamp(2, MAX_COLS);
        let rows = size.rows.clamp(2, MAX_ROWS);
        if let Some(master) = &self.master {
            let _ = master.resize(PtySize { cols, rows, ..size });
        }
        if let Ok(mut parser) = self.output.parser.lock() {
            let (current_rows, current_cols) = parser.screen().size();
            if current_rows.get() == rows && current_cols.get() == cols {
                return;
            }
            parser.set_size(
                NonZeroU16::new(rows).unwrap(),
                NonZeroU16::new(cols).unwrap(),
            );
            self.output.changed(&parser);
        }
    }

    /// Ask the shell and its current foreground job to stop, then escalate in
    /// the background so closing a tab never blocks the UI thread. The
    /// foreground group is read from the live PTY, not remembered from spawn.
    pub(crate) fn close(&mut self) {
        if self.closed {
            return;
        }
        self.begin_shutdown();
        let session = self.process_id;
        let master = self.master.take();
        if let Some(mut child) = self.child.take() {
            let _ = thread::Builder::new()
                .name("caelum-terminal-reaper".into())
                .spawn(move || {
                    let deadline = Instant::now() + READER_WAIT;
                    let mut alive = true;
                    while Instant::now() < deadline {
                        if child.try_wait().ok().flatten().is_some() {
                            alive = false;
                            break;
                        }
                        thread::sleep(Duration::from_millis(10));
                    }
                    let foreground = master
                        .as_ref()
                        .and_then(|master| master.process_group_leader())
                        .filter(|group| *group > 0);
                    if alive {
                        signal_groups(foreground, session, session, Signal::Kill);
                        let _ = child.kill();
                        let _ = child.wait();
                    } else {
                        signal_groups(foreground, None, session, Signal::Kill);
                    }
                    drop(master);
                });
        }
    }

    /// First teardown phase for the whole workspace: request HUP and stop input
    /// without waiting. `Terminals` waits once for every shell together.
    pub(crate) fn begin_shutdown(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        let foreground = self.foreground_group();
        signal_groups(foreground, self.process_id, self.process_id, Signal::Hangup);
        // Dropping the sole sender lets the writer drain queued input and stop.
        self.writer.take();
    }

    /// Final teardown phase: re-read the live foreground group, kill the
    /// process session, then join the reader and writer threads.
    pub(crate) fn finish_shutdown(&mut self) {
        let session = self.process_id;
        let foreground = self.foreground_group();
        signal_groups(foreground, session, session, Signal::Kill);
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let deadline = Instant::now() + Duration::from_millis(100);
            while Instant::now() < deadline && child.try_wait().ok().flatten().is_none() {
                thread::sleep(Duration::from_millis(2));
            }
        }
        self.master.take();
        self.join_bounded();
    }

    /// Close and wait for the process and reader/writer threads, bounded so an
    /// ignored HUP cannot hang a test.
    #[cfg(test)]
    pub(crate) fn shutdown(&mut self) {
        self.begin_shutdown();
        let deadline = Instant::now() + READER_WAIT;
        while Instant::now() < deadline {
            if self.child_exited() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        self.finish_shutdown();
    }

    fn join_bounded(&mut self) {
        let threads = [self.reader.take(), self.writer_thread.take()];
        let deadline = Instant::now() + Duration::from_millis(20);
        while Instant::now() < deadline && !threads.iter().flatten().all(JoinHandle::is_finished) {
            thread::sleep(Duration::from_millis(2));
        }
        for thread in threads
            .into_iter()
            .flatten()
            .filter(JoinHandle::is_finished)
        {
            let _ = thread.join();
        }
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        self.close();
    }
}

#[derive(Clone, Copy)]
enum Signal {
    Hangup,
    Kill,
}

#[cfg(unix)]
fn signal_groups(
    foreground: Option<i32>,
    process: Option<u32>,
    session: Option<u32>,
    signal: Signal,
) {
    let Some(session) = session.and_then(|sid| i32::try_from(sid).ok()) else {
        return;
    };
    let signal = match signal {
        Signal::Hangup => libc::SIGHUP,
        Signal::Kill => libc::SIGKILL,
    };
    let signal_group = |group: i32| {
        if group <= 0 {
            return;
        }
        // A group from this PTY session is safe to signal. A recycled PID in
        // another session is not, even if tcgetpgrp briefly reported it.
        if unsafe { libc::getsid(group) } != session {
            return;
        }
        unsafe {
            libc::kill(-group, signal);
        }
    };
    if let Some(group) = foreground {
        signal_group(group);
    }
    if let Some(pid) = process.and_then(|pid| i32::try_from(pid).ok()) {
        signal_group(pid);
    }
}

#[cfg(not(unix))]
fn signal_groups(_: Option<i32>, _: Option<u32>, _: Option<u32>, _: Signal) {}

/// Paste text with the shell's current bracketed-paste mode. Bracketed paste
/// keeps multi-line text from executing each line while the shell still sees
/// the real contents.
pub(crate) fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    if bracketed {
        let mut bytes = Vec::with_capacity(text.len() + 12);
        bytes.extend_from_slice(b"\x1b[200~");
        bytes.extend_from_slice(text.as_bytes());
        bytes.extend_from_slice(b"\x1b[201~");
        bytes
    } else {
        let mut bytes = Vec::with_capacity(text.len());
        let mut rest = text;
        while let Some((line, tail)) = rest.split_once('\n') {
            bytes.extend_from_slice(line.strip_suffix('\r').unwrap_or(line).as_bytes());
            bytes.push(b'\r');
            rest = tail;
        }
        bytes.extend_from_slice(rest.as_bytes());
        bytes
    }
}

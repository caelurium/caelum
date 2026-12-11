//! One persistent local shell in a real PTY, rendered through a vt100 screen.
//!
//! Output is parsed off the UI thread into a bounded screen; the desktop only
//! ever locks that screen for a frame. Input is queued to a writer thread so a
//! slow foreground job cannot block the frame loop.
use std::{
    ffi::OsStr,
    io::{Read, Write},
    num::NonZeroU16,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use rune::Waker;

use super::shell;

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

enum Input {
    Bytes(Vec<u8>),
    Stop,
}

pub(crate) struct PtySession {
    parser: Arc<Mutex<vt100::Parser>>,
    writer: Option<Sender<Input>>,
    master: Option<Box<dyn MasterPty + Send>>,
    child: Option<Box<dyn portable_pty::Child + Send + Sync>>,
    process_id: Option<u32>,
    reader: Option<JoinHandle<()>>,
    writer_thread: Option<JoinHandle<()>>,
    eof: Arc<AtomicBool>,
    revision: Arc<AtomicU64>,
    reader_done: Arc<AtomicBool>,
    writer_done: Arc<AtomicBool>,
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

        let parser = Arc::new(Mutex::new(vt100::Parser::new(
            NonZeroU16::new(rows).unwrap_or(NonZeroU16::MIN),
            NonZeroU16::new(cols).unwrap_or(NonZeroU16::MIN),
            SCROLLBACK,
        )));
        let eof = Arc::new(AtomicBool::new(false));
        let revision = Arc::new(AtomicU64::new(0));
        let reader_done = Arc::new(AtomicBool::new(false));
        let writer_done = Arc::new(AtomicBool::new(false));

        let read_parser = Arc::clone(&parser);
        let read_eof = Arc::clone(&eof);
        let read_revision = Arc::clone(&revision);
        let read_done = Arc::clone(&reader_done);
        let read_wake = wake.clone();
        let reader_thread = thread::Builder::new()
            .name("caelum-terminal-reader".into())
            .spawn(move || {
                let mut buffer = [0u8; READ_BYTES];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(read) => {
                            if let Ok(mut parser) = read_parser.lock() {
                                parser.process(&buffer[..read]);
                            }
                            read_revision.fetch_add(1, Ordering::Relaxed);
                            read_wake();
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
                read_eof.store(true, Ordering::Release);
                read_revision.fetch_add(1, Ordering::Relaxed);
                read_done.store(true, Ordering::Release);
                read_wake();
            })
            .map_err(|error| format!("Could not start the terminal reader: {error}"))?;

        let (input, receiver) = mpsc::channel();
        let writer_finished = Arc::clone(&writer_done);
        let writer_thread = thread::Builder::new()
            .name("caelum-terminal-writer".into())
            .spawn(move || {
                while let Ok(input) = receiver.recv() {
                    match input {
                        Input::Bytes(bytes) => {
                            if writer.write_all(&bytes).is_err() || writer.flush().is_err() {
                                break;
                            }
                        }
                        Input::Stop => break,
                    }
                }
                writer_finished.store(true, Ordering::Release);
            })
            .map_err(|error| format!("Could not start the terminal writer: {error}"))?;

        Ok(Self {
            parser,
            writer: Some(input),
            master: Some(pair.master),
            child: Some(child),
            process_id,
            reader: Some(reader_thread),
            writer_thread: Some(writer_thread),
            eof,
            revision,
            reader_done,
            writer_done,
            closed: false,
        })
    }

    /// A static, parsed screen for previews, with no child process or threads.
    pub(crate) fn fixture(cols: u16, rows: u16, bytes: &[u8]) -> Self {
        let mut parser = vt100::Parser::new(
            NonZeroU16::new(rows.clamp(2, MAX_ROWS)).unwrap_or(NonZeroU16::MIN),
            NonZeroU16::new(cols.clamp(2, MAX_COLS)).unwrap_or(NonZeroU16::MIN),
            SCROLLBACK,
        );
        parser.process(bytes);
        Self {
            parser: Arc::new(Mutex::new(parser)),
            writer: None,
            master: None,
            child: None,
            process_id: None,
            reader: None,
            writer_thread: None,
            eof: Arc::new(AtomicBool::new(false)),
            revision: Arc::new(AtomicU64::new(0)),
            reader_done: Arc::new(AtomicBool::new(true)),
            writer_done: Arc::new(AtomicBool::new(true)),
            closed: false,
        }
    }

    pub(crate) fn parser(&self) -> std::sync::MutexGuard<'_, vt100::Parser> {
        self.parser
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// Monotonic output/resize revision; the desktop polls this so a waker
    /// alone repaints an otherwise unchanged view.
    pub(crate) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn process_id(&self) -> Option<u32> {
        self.process_id
    }

    #[cfg(test)]
    fn foreground_group_for_test(&self) -> Option<i32> {
        self.foreground_group()
    }

    pub(crate) fn scrollback_len(&self) -> usize {
        self.parser().screen().scrollback_len()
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
        self.writer.is_some() && !self.eof.load(Ordering::Acquire)
    }

    pub(crate) fn has_exited(&self) -> bool {
        self.eof.load(Ordering::Acquire)
    }

    pub(crate) fn write(&self, bytes: Vec<u8>) -> bool {
        self.writer
            .as_ref()
            .is_some_and(|input| input.send(Input::Bytes(bytes)).is_ok())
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
        if let Ok(mut parser) = self.parser.lock() {
            let (current_rows, current_cols) = parser.screen().size();
            if current_rows.get() == rows && current_cols.get() == cols {
                return;
            }
            parser.set_size(
                NonZeroU16::new(rows).unwrap_or(NonZeroU16::MIN),
                NonZeroU16::new(cols).unwrap_or(NonZeroU16::MIN),
            );
        }
        self.revision.fetch_add(1, Ordering::Relaxed);
    }

    /// Ask the shell and its current foreground job to stop, then escalate in
    /// the background so closing a tab never blocks the UI thread. The
    /// foreground group is read from the live PTY, not remembered from spawn.
    pub(crate) fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        let session = self.process_id;
        let foreground = self.foreground_group();
        signal_groups(foreground, session, session, Signal::Hangup);
        if let Some(input) = self.writer.take() {
            let _ = input.send(Input::Stop);
        }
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
                    if alive {
                        let foreground = master
                            .as_ref()
                            .and_then(|master| master.process_group_leader())
                            .filter(|group| *group > 0);
                        signal_groups(foreground, session, session, Signal::Kill);
                        let _ = child.kill();
                        let _ = child.wait();
                    } else {
                        let foreground = master
                            .as_ref()
                            .and_then(|master| master.process_group_leader())
                            .filter(|group| *group > 0);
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
        if let Some(input) = self.writer.take() {
            let _ = input.send(Input::Stop);
        }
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
        let deadline = Instant::now() + Duration::from_millis(20);
        while Instant::now() < deadline
            && !(self.reader_done.load(Ordering::Acquire)
                && self.writer_done.load(Ordering::Acquire))
        {
            thread::sleep(Duration::from_millis(2));
        }
        if self.reader_done.load(Ordering::Acquire) {
            if let Some(reader) = self.reader.take() {
                let _ = reader.join();
            }
        } else {
            self.reader.take();
        }
        if self.writer_done.load(Ordering::Acquire) {
            if let Some(writer) = self.writer_thread.take() {
                let _ = writer.join();
            }
        } else {
            self.writer_thread.take();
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
        text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wake() -> Waker {
        Arc::new(|| {})
    }

    fn wait_for(session: &PtySession, needle: &str) {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            {
                let parser = session.parser();
                if parser.screen().contents().contains(needle) {
                    return;
                }
            }
            assert!(Instant::now() < deadline, "missing {needle:?}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn sleep_pid(session: &PtySession) -> Option<u32> {
        let parser = session.parser();
        parser
            .screen()
            .contents()
            .lines()
            .find_map(|line| line.trim().parse::<u32>().ok())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn login_shell_loads_its_profile_path_and_keeps_the_project_cwd() {
        let root =
            std::env::temp_dir().join(format!("caelum-terminal-login-{}", std::process::id()));
        let home = root.join("home");
        let checkout = root.join(format!("checkout-{}-login", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&checkout).unwrap();
        std::fs::write(
            home.join(".profile"),
            "PATH=\"$HOME/profile-bin:$PATH\"\nexport PATH\n",
        )
        .unwrap();
        let spawn = Spawn::local_shell(&checkout)
            .env("HOME", &home)
            .env("SHELL", "/bin/sh");
        let mut session = PtySession::spawn(
            spawn,
            PtySize {
                cols: 40,
                rows: 12,
                ..PtySize::default()
            },
            wake(),
        )
        .unwrap();
        assert!(session.write(
            b"printf 'CAELUM_PATH_%s\\n' \"$(basename \"${PATH%%:*}\")\"; printf 'CAELUM_CWD_%s\\n' \"$(basename \"$PWD\")\"\r".to_vec()
        ));
        wait_for(&session, "CAELUM_PATH_profile-bin");
        wait_for(&session, checkout.file_name().unwrap().to_str().unwrap());
        session.shutdown();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn inherited_launcher_shell_does_not_replace_the_account_login_shell() {
        let root =
            std::env::temp_dir().join(format!("caelum-terminal-account-{}", std::process::id()));
        let home = root.join("home");
        let checkout = root.join("checkout");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&checkout).unwrap();
        // Inject the launcher value instead of mutating this process's
        // environment, which parallel tests share.
        let spawn = Spawn::local_shell_with(
            &checkout,
            Some(OsStr::new("/bin/bash")),
            Some(OsStr::new("/bin/sh")),
        )
        .env("HOME", &home);
        assert!(
            spawn.0.is_default_prog(),
            "macOS must keep the login-shell argv0"
        );
        assert_eq!(spawn.0.get_env("SHELL"), Some(OsStr::new("/bin/sh")));
        let mut session = PtySession::spawn(
            spawn,
            PtySize {
                cols: 40,
                rows: 12,
                ..PtySize::default()
            },
            wake(),
        )
        .unwrap();
        assert!(
            session.write(
                b"printf 'CAELUM_LOGIN_%s\\n' \"$0\"; printf 'CAELUM_SHELL_%s\\n' \"$SHELL\"\r"
                    .to_vec()
            )
        );
        wait_for(&session, "CAELUM_LOGIN_-sh");
        wait_for(&session, "CAELUM_SHELL_/bin/sh");
        let contents = session.parser().screen().contents();
        assert!(!contents.contains("CAELUM_LOGIN_-bash"), "{contents:?}");
        session.shutdown();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn linux_uses_the_account_shell_without_a_login_argv() {
        let spawn = Spawn::local_shell_with(
            std::env::temp_dir(),
            Some(OsStr::new("/bin/bash")),
            Some(OsStr::new("/bin/sh")),
        );
        assert!(!spawn.0.is_default_prog());
        assert_eq!(spawn.0.get_env("SHELL"), Some(OsStr::new("/bin/sh")));
        assert_eq!(
            spawn.0.get_argv().first().map(|arg| arg.as_os_str()),
            Some(OsStr::new("/bin/sh"))
        );
    }

    #[cfg(unix)]
    fn shell() -> PtySession {
        shell_at(&std::env::temp_dir(), &[])
    }

    #[cfg(unix)]
    fn shell_at(cwd: &Path, args: &[&str]) -> PtySession {
        let mut command = CommandBuilder::new("/bin/sh");
        command.args(args);
        command.cwd(cwd);
        PtySession::spawn(
            Spawn(command),
            PtySize {
                cols: 40,
                rows: 12,
                ..PtySize::default()
            },
            wake(),
        )
        .unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn pty_runs_commands_and_parses_ansi_colour() {
        let session = shell();
        assert!(session.write(b"printf '\\033[31mred\\033[0m ready\\n'\r".to_vec()));
        wait_for(&session, "red ready");
        let parser = session.parser();
        let screen = parser.screen();
        let mut red = false;
        for row in 0..screen.size().0.get() {
            for col in 0..screen.size().1.get() {
                let Some(cell) = screen.cell(row, col) else {
                    continue;
                };
                if cell.contents() == "r"
                    && cell.fgcolor() == vt100::Color::Idx(1)
                    && screen.contents().contains("red ready")
                {
                    red = true;
                }
            }
        }
        assert!(red, "{:?}", screen.contents());
    }

    #[cfg(unix)]
    #[test]
    fn resize_reaches_the_shell() {
        let session = shell();
        assert!(session.write(b"stty size\r".to_vec()));
        wait_for(&session, "12 40");
        session.resize(PtySize {
            cols: 30,
            rows: 10,
            ..PtySize::default()
        });
        assert!(session.write(b"stty size\r".to_vec()));
        wait_for(&session, "10 30");
    }

    #[cfg(unix)]
    #[test]
    fn checkouts_have_independent_screens_and_shells() {
        let root =
            std::env::temp_dir().join(format!("caelum-terminal-tabs-{}", std::process::id()));
        let first = root.join("checkout-one-a1b2");
        let second = root.join("checkout-two-c3d4");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let one = shell_at(&first, &[]);
        let two = shell_at(&second, &[]);
        assert!(one.write(b"pwd\r".to_vec()));
        assert!(two.write(b"pwd\r".to_vec()));
        wait_for(&one, first.to_str().unwrap());
        wait_for(&two, second.to_str().unwrap());
        let one = one.parser();
        let two = two.parser();
        assert!(!one.screen().contents().contains(second.to_str().unwrap()));
        assert!(!two.screen().contents().contains(first.to_str().unwrap()));
        drop((one, two));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn output_revision_changes_so_the_ui_can_repaint_at_rest() {
        let session = shell();
        let before = session.revision();
        assert!(session.write(b"printf 'revision-ready\\n'\r".to_vec()));
        wait_for(&session, "revision-ready");
        assert!(session.revision() > before);
    }

    #[cfg(unix)]
    #[test]
    fn scrollback_is_bounded_and_readable() {
        let session = shell();
        assert!(
            session
                .write(b"i=1; while [ $i -le 60 ]; do echo line-$i; i=$((i+1)); done\r".to_vec())
        );
        wait_for(&session, "line-60");
        assert!(session.scrollback_len() > 0);
        let mut parser = session.parser();
        parser.screen_mut().set_scrollback(10);
        assert!(parser.screen().contents().contains("line-"));
    }

    #[cfg(unix)]
    #[test]
    fn close_reads_the_live_foreground_group_when_a_job_owns_the_pty() {
        let session = shell();
        assert!(session.write(b"sleep 30 & echo PID:$!\r".to_vec()));
        wait_for(&session, "PID:");
        let pid = {
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                let contents = {
                    let parser = session.parser();
                    parser.screen().contents()
                };
                if let Some(pid) = contents.rsplit("PID:").next().and_then(|rest| {
                    rest.trim_start()
                        .split(|c: char| !c.is_ascii_digit())
                        .next()
                        .filter(|pid| !pid.is_empty())
                        .and_then(|pid| pid.parse::<u32>().ok())
                }) {
                    break pid;
                }
                assert!(Instant::now() < deadline, "missing sleep pid: {contents:?}");
                thread::sleep(Duration::from_millis(10));
            }
        };
        assert!(session.write(b"fg\r".to_vec()));
        let deadline = Instant::now() + Duration::from_secs(2);
        while session.foreground_group_for_test() != i32::try_from(pid).ok() {
            assert!(Instant::now() < deadline, "fg did not take the terminal");
            thread::sleep(Duration::from_millis(10));
        }
        let mut session = session;
        session.shutdown();
        let deadline = Instant::now() + Duration::from_secs(2);
        while unsafe { libc::kill(pid as i32, 0) } == 0 {
            assert!(Instant::now() < deadline, "foreground job {pid} survived");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(unix)]
    #[test]
    fn signalling_ignores_a_group_from_another_session() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let pid = child.id();
        signal_groups(Some(pid as i32), None, Some(pid), Signal::Kill);
        assert_eq!(
            unsafe { libc::kill(pid as i32, 0) },
            0,
            "an unrelated process group was signalled"
        );
        let _ = child.kill();
        let _ = child.wait();
    }

    #[cfg(unix)]
    #[test]
    fn closing_a_tab_stops_the_shell_process_group() {
        let session = shell_at(&std::env::temp_dir(), &["-c", "sleep 30 & echo $!; wait"]);
        let pid = loop {
            if let Some(pid) = sleep_pid(&session) {
                break pid;
            }
            assert!(!session.has_exited(), "shell exited before printing a pid");
            thread::sleep(Duration::from_millis(10));
        };
        let mut session = session;
        session.shutdown();
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let alive = unsafe { libc::kill(pid as i32, 0) } == 0;
            if !alive {
                break;
            }
            assert!(Instant::now() < deadline, "sleep {pid} survived close");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn fixture_has_no_process() {
        let session = PtySession::fixture(40, 6, b"$ cargo test\r\ntest result: ok\r\n");
        assert!(!session.is_running());
        assert!(
            session
                .parser()
                .screen()
                .contents()
                .contains("test result: ok")
        );
    }

    #[test]
    fn bracketed_paste_is_wrapped_only_when_enabled() {
        assert_eq!(paste_bytes("a\nb", false), b"a\rb".to_vec());
        assert_eq!(
            paste_bytes("a\nb", true),
            b"\x1b[200~a\nb\x1b[201~".to_vec()
        );
    }
}

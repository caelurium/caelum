//! One persistent local shell in a real PTY, rendered through a vt100 screen.
//!
//! Output is parsed off the UI thread into a bounded screen; the desktop only
//! ever locks that screen for a frame. Input is queued to a writer thread so a
//! slow foreground job cannot block the frame loop.
use std::{
    ffi::OsString,
    io::{Read, Write},
    num::NonZeroU16,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use rune::Waker;

/// Keep the parser's memory bounded even when a command floods the terminal.
pub(crate) const SCROLLBACK: usize = 1_000;
pub(crate) const MAX_COLS: u16 = 240;
pub(crate) const MAX_ROWS: u16 = 80;
const READ_BYTES: usize = 8 * 1024;
const READER_WAIT: Duration = Duration::from_millis(250);

/// Everything needed to start a local process in a PTY.
///
/// The program, arguments, working directory and environment are explicit, like
/// [`std::process::Command`]. The local terminal passes [`Spawn::local_shell`].
/// A remote terminal transport may instead pass an `ssh` program and arguments
/// **only after** its peer has proved a trusted transport; this type never
/// guesses a host or silently falls back to a local checkout.
pub(crate) struct Spawn {
    pub program: OsString,
    pub args: Vec<OsString>,
    /// A local working directory, or `None` for a transport such as SSH whose
    /// checkout lives on the remote host.
    pub cwd: Option<PathBuf>,
    pub env: Vec<(OsString, OsString)>,
}

impl Spawn {
    pub(crate) fn new(
        program: impl Into<OsString>,
        args: impl IntoIterator<Item = impl Into<OsString>>,
        cwd: impl Into<PathBuf>,
    ) -> Self {
        Self {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
            cwd: Some(cwd.into()),
            env: Vec::new(),
        }
    }

    /// A transport command with no local working directory. The caller must
    /// supply a verified remote checkout in the argv; nothing is inferred here.
    pub(crate) fn detached(
        program: impl Into<OsString>,
        args: impl IntoIterator<Item = impl Into<OsString>>,
    ) -> Self {
        Self {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
            cwd: None,
            env: vec![
                ("TERM".into(), "xterm-256color".into()),
                ("COLORTERM".into(), "truecolor".into()),
            ],
        }
    }

    /// The user's shell in the selected local checkout. No remote target is
    /// inferred from the project path.
    pub(crate) fn local_shell(cwd: impl Into<PathBuf>) -> Self {
        let program = std::env::var_os("SHELL")
            .filter(|shell| !shell.is_empty())
            .unwrap_or_else(|| {
                if cfg!(windows) {
                    std::env::var_os("COMSPEC").unwrap_or_else(|| "cmd.exe".into())
                } else {
                    "/bin/sh".into()
                }
            });
        Self::new(program, std::iter::empty::<OsString>(), cwd)
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .env("TERM_PROGRAM", "Caelum")
    }

    pub(crate) fn env(mut self, key: impl Into<OsString>, value: impl Into<OsString>) -> Self {
        self.env.push((key.into(), value.into()));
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
    foreground_group: Option<i32>,
    reader: Option<JoinHandle<()>>,
    writer_thread: Option<JoinHandle<()>>,
    eof: Arc<AtomicBool>,
    closed: bool,
}

impl PtySession {
    pub(crate) fn spawn(spawn: Spawn, cols: u16, rows: u16, wake: Waker) -> Result<Self, String> {
        if spawn.program.is_empty() {
            return Err("The terminal shell is empty.".into());
        }
        if let Some(cwd) = &spawn.cwd
            && !cwd.is_dir()
        {
            return Err("The checkout directory is not available.".into());
        }
        let cols = cols.clamp(2, MAX_COLS);
        let rows = rows.clamp(2, MAX_ROWS);
        let size = PtySize {
            rows,
            cols,
            pixel_width: cols.saturating_mul(7),
            pixel_height: rows.saturating_mul(17),
        };
        let pair = native_pty_system()
            .openpty(size)
            .map_err(|error| format!("Could not open a terminal: {error}"))?;
        let mut command = CommandBuilder::new(&spawn.program);
        command.args(&spawn.args);
        if let Some(cwd) = &spawn.cwd {
            command.cwd(cwd);
        }
        for (key, value) in &spawn.env {
            command.env(key, value);
        }
        let child = pair.slave.spawn_command(command).map_err(|error| {
            format!(
                "Could not start {}: {error}",
                spawn.program.to_string_lossy()
            )
        })?;
        drop(pair.slave);
        let process_id = child.process_id();
        #[cfg(unix)]
        let foreground_group = pair.master.process_group_leader();
        #[cfg(not(unix))]
        let foreground_group = None;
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

        let read_parser = Arc::clone(&parser);
        let read_eof = Arc::clone(&eof);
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
                            read_wake();
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
                read_eof.store(true, Ordering::Release);
                read_wake();
            })
            .map_err(|error| format!("Could not start the terminal reader: {error}"))?;

        let (input, receiver) = mpsc::channel();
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
            })
            .map_err(|error| format!("Could not start the terminal writer: {error}"))?;

        Ok(Self {
            parser,
            writer: Some(input),
            master: Some(pair.master),
            child: Some(child),
            process_id,
            foreground_group,
            reader: Some(reader_thread),
            writer_thread: Some(writer_thread),
            eof,
            closed: false,
        })
    }

    /// A static, parsed screen with no child or threads. Preview scenes use this
    /// so opening the Terminal tab never starts a process.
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
            foreground_group: None,
            reader: None,
            writer_thread: None,
            eof: Arc::new(AtomicBool::new(false)),
            closed: false,
        }
    }

    pub(crate) fn parser(&self) -> std::sync::MutexGuard<'_, vt100::Parser> {
        self.parser
            .lock()
            .unwrap_or_else(|error| error.into_inner())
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

    pub(crate) fn resize(&self, cols: u16, rows: u16) {
        let cols = cols.clamp(2, MAX_COLS);
        let rows = rows.clamp(2, MAX_ROWS);
        if let Ok(parser) = self.parser.lock() {
            let (current_rows, current_cols) = parser.screen().size();
            if current_rows.get() == rows && current_cols.get() == cols {
                return;
            }
        }
        if let Some(master) = &self.master {
            let _ = master.resize(PtySize {
                rows,
                cols,
                pixel_width: cols.saturating_mul(7),
                pixel_height: rows.saturating_mul(17),
            });
        }
        if let Ok(mut parser) = self.parser.lock() {
            parser.set_size(
                NonZeroU16::new(rows).unwrap_or(NonZeroU16::MIN),
                NonZeroU16::new(cols).unwrap_or(NonZeroU16::MIN),
            );
        }
    }

    /// Ask the shell and its foreground job to stop, then escalate in the
    /// background so closing a tab never blocks the UI thread.
    pub(crate) fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        let foreground = self.foreground_group;
        let process = self.process_id;
        signal_groups(foreground, process, Signal::Hangup);
        if let Some(input) = self.writer.take() {
            let _ = input.send(Input::Stop);
        }
        self.master.take();
        if let Some(mut child) = self.child.take() {
            let _ = thread::Builder::new()
                .name("caelum-terminal-reaper".into())
                .spawn(move || {
                    let deadline = Instant::now() + READER_WAIT;
                    while Instant::now() < deadline {
                        if child.try_wait().ok().flatten().is_some() {
                            return;
                        }
                        thread::sleep(Duration::from_millis(10));
                    }
                    signal_groups(foreground, process, Signal::Kill);
                    let _ = child.kill();
                    let _ = child.wait();
                });
        }
    }

    /// Close and wait for the process and reader/writer threads. Used when the
    /// whole workspace quits, never by a click.
    pub(crate) fn shutdown(&mut self) {
        if self.closed {
            self.join();
            return;
        }
        self.closed = true;
        let foreground = self.foreground_group;
        let process = self.process_id;
        if let Some(input) = self.writer.take() {
            let _ = input.send(Input::Stop);
        }
        if let Some(master) = self.master.take() {
            let _ = master.resize(PtySize {
                rows: 2,
                cols: 2,
                pixel_width: 0,
                pixel_height: 0,
            });
        }
        signal_groups(foreground, process, Signal::Hangup);
        if let Some(mut child) = self.child.take() {
            let deadline = Instant::now() + READER_WAIT;
            while Instant::now() < deadline {
                if child.try_wait().ok().flatten().is_some() {
                    self.join();
                    return;
                }
                thread::sleep(Duration::from_millis(5));
            }
            signal_groups(foreground, process, Signal::Kill);
            let _ = child.kill();
            let _ = child.wait();
        }
        self.join();
    }

    fn join(&mut self) {
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        if let Some(writer) = self.writer_thread.take() {
            let _ = writer.join();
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
fn signal_groups(foreground: Option<i32>, process: Option<u32>, signal: Signal) {
    let signal = match signal {
        Signal::Hangup => libc::SIGHUP,
        Signal::Kill => libc::SIGKILL,
    };
    if let Some(group) = foreground.filter(|group| *group > 0) {
        unsafe {
            libc::kill(-group, signal);
        }
    }
    if let Some(process) = process.and_then(|pid| i32::try_from(pid).ok()) {
        unsafe {
            libc::kill(-process, signal);
        }
    }
}

#[cfg(not(unix))]
fn signal_groups(_: Option<i32>, _: Option<u32>, _: Signal) {}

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
    use std::path::Path;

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

    #[cfg(unix)]
    fn shell() -> PtySession {
        PtySession::spawn(
            Spawn::new("/bin/sh", std::iter::empty::<&str>(), std::env::temp_dir()),
            40,
            12,
            wake(),
        )
        .unwrap()
    }

    #[cfg(unix)]
    fn shell_at(cwd: &Path) -> PtySession {
        PtySession::spawn(
            Spawn::new("/bin/sh", std::iter::empty::<&str>(), cwd),
            40,
            12,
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
        session.resize(30, 10);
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
        let one = shell_at(&first);
        let two = shell_at(&second);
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
    fn closing_a_tab_stops_the_shell_process_group() {
        let session = PtySession::spawn(
            Spawn::new(
                "/bin/sh",
                ["-c", "sleep 30 & echo $!; wait"],
                std::env::temp_dir(),
            ),
            40,
            12,
            wake(),
        )
        .unwrap();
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

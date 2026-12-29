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
    let root = std::env::temp_dir().join(format!("caelum-terminal-login-{}", std::process::id()));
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
    let root = std::env::temp_dir().join(format!("caelum-terminal-account-{}", std::process::id()));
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
    assert!(session.write(
        b"printf 'CAELUM_LOGIN_%s\\n' \"$0\"; printf 'CAELUM_SHELL_%s\\n' \"$SHELL\"\r".to_vec()
    ));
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
    let root = std::env::temp_dir().join(format!("caelum-terminal-tabs-{}", std::process::id()));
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
        session.write(b"i=1; while [ $i -le 60 ]; do echo line-$i; i=$((i+1)); done\r".to_vec())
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
    while session.foreground_group() != i32::try_from(pid).ok() {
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
fn wheel_history_bound_follows_resize_and_is_capped() {
    let session = PtySession::fixture(20, 4, &b"line\r\n".repeat(SCROLLBACK + 10));
    assert_eq!(session.scrollback_len(), SCROLLBACK);
    session.resize(PtySize {
        rows: 8,
        cols: 20,
        ..PtySize::default()
    });
    assert_eq!(session.scrollback_len(), SCROLLBACK - 4);
    assert_eq!(
        session.scrollback_len(),
        session.parser().screen().scrollback_len()
    );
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
        paste_bytes("a\r\nb\rc\n\n界\r\n", false),
        "a\rb\rc\r\r界\r".as_bytes()
    );
    assert_eq!(
        paste_bytes("a\nb", true),
        b"\x1b[200~a\nb\x1b[201~".to_vec()
    );
}

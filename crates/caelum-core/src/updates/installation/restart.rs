use super::{Destination, Installed, Kind};
use std::{
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

impl Destination {
    fn launch_command(&self, project: Option<&str>, supervise: bool) -> Command {
        let mut command = match self.kind {
            Kind::Mac => {
                // A directly spawned executable inherits the old app's Dock coalition.
                // Launch Services must start a new instance while the old one supervises it.
                let mut open = Command::new("/usr/bin/open");
                open.arg("-n");
                if supervise {
                    open.arg("-W");
                }
                open.arg("-a").arg(&self.path);
                for key in [
                    "CAELUM_STATE",
                    "HOME",
                    "PATH",
                    "XDG_DATA_HOME",
                    "XDG_CONFIG_HOME",
                    "XDG_STATE_HOME",
                ] {
                    if let Some(value) = std::env::var_os(key) {
                        let mut assignment = std::ffi::OsString::from(format!("{key}="));
                        assignment.push(value);
                        open.arg("--env").arg(assignment);
                    }
                }
                if project.is_some() {
                    open.arg("--args");
                }
                open
            }
            Kind::AppImage => {
                let mut image = Command::new(&self.path);
                image.arg("--appimage-extract-and-run");
                image
            }
        };
        if let Some(project) = project {
            if crate::remote::native::checkout_id(project).is_some() {
                // The saved session owns the remote checkout. --project opens a local directory.
                command.arg("--restore-session");
            } else {
                command.args(["--project", project]);
            }
        }
        command
    }

    fn launch(&self, project: Option<&str>, supervise: bool) -> Result<Child, String> {
        let mut child = self
            .launch_command(project, supervise)
            .env_remove("APPIMAGE")
            .env_remove("APPDIR")
            .env_remove("ARGV0")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| e.to_string())?;
        // Without -W, `open` reports whether Launch Services accepted recovery.
        if self.kind == Kind::Mac && !supervise {
            let status = child.wait().map_err(|e| e.to_string())?;
            if !status.success() {
                return Err(format!("Launch Services failed ({status})"));
            }
        }
        Ok(child)
    }
}

impl Installed {
    /// After UI/runtime/store shutdown, supervise the new process until it has
    /// drawn and restored the workspace. An early exit restores the previous app.
    pub fn relaunch(&self, project: Option<&str>) -> Result<(), String> {
        let mut child = self.supervise(project)?;
        // Only the `open -W` waiter belongs to us. Leaving it alive would
        // itself keep the old Dock entry around until the next quit.
        if self.prepared.destination.kind == Kind::Mac && child.kill().is_ok() {
            let _ = child.wait();
        }
        Ok(())
    }

    pub(super) fn supervise(&self, project: Option<&str>) -> Result<Child, String> {
        let stage = &self.prepared.stage;
        let destination = &self.prepared.destination;
        stage.lock.unlock().map_err(|e| e.to_string())?;
        let started = destination.launch(project, true).and_then(|mut child| {
            let deadline = Instant::now() + Duration::from_secs(60);
            loop {
                if !stage.root.join("receipt.json").exists() {
                    return Ok(child);
                }
                if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                    return Err(format!(
                        "The new application exited before startup ({status})"
                    ));
                }
                if Instant::now() >= deadline {
                    return Ok(child);
                }

                thread::sleep(Duration::from_millis(100));
            }
        });
        match started {
            Ok(child) => Ok(child),
            Err(error) => {
                stage
                    .lock
                    .try_lock()
                    .map_err(|_| "Could not lock the update for recovery".to_owned())?;
                self.rollback()?;
                stage.lock.unlock().map_err(|e| e.to_string())?;
                destination.launch(project, false).map_err(|e| {
                    format!("The previous version was restored. Launch Caelum manually: {e}")
                })?;
                Err(format!("Could not restart the update ({error}); restored and launched the previous version."))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::updates::installation::tests::prepared;
    use std::ffi::OsStr;

    #[test]
    fn remote_restarts_restore_the_session_without_passing_a_directory() {
        for (kind, before) in [
            (Kind::Mac, "--args"),
            (Kind::AppImage, "--appimage-extract-and-run"),
        ] {
            let (_dir, prepared) = prepared(kind);
            for project in ["ssh://checkout/ssh-example/opencode", "boat://checkout/vm"] {
                let command = prepared.destination.launch_command(Some(project), true);
                let args: Vec<_> = command.get_args().collect();
                assert!(args.ends_with(&[before, "--restore-session"].map(OsStr::new)));
                assert!(!args
                    .iter()
                    .any(|arg| *arg == "--project" || *arg == project));
            }
        }
    }

    #[test]
    fn mac_restart_opens_the_installed_bundle_and_only_waits_during_startup() {
        let (_dir, prepared) = prepared(Kind::Mac);
        let destination = &prepared.destination;
        let project = "/work/project café & notes";
        for supervise in [true, false] {
            let command = destination.launch_command(Some(project), supervise);
            assert_eq!(command.get_program(), "/usr/bin/open");
            let args: Vec<_> = command.get_args().collect();
            assert!(args.contains(&OsStr::new("-n")));
            assert_eq!(args.contains(&OsStr::new("-W")), supervise);
            assert!(args
                .windows(2)
                .any(|pair| pair == [OsStr::new("-a"), destination.path.as_os_str()]));
            assert!(args.ends_with(&["--args", "--project", project].map(OsStr::new)));
        }
        let home = destination.launch_command(None, true);
        assert!(!home
            .get_args()
            .any(|arg| arg == "--args" || arg == "--project"));
    }
}

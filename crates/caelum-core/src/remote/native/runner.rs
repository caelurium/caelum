use super::{ssh, Access, NativeTarget};
use crate::remote::{boat::Boat, checkout::valid_root};
use russh_sftp::protocol::{FileAttributes, OpenFlags};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

mod release;
mod service;

pub(super) const VERSION: &str = "2.4.2";

impl Access {
    pub(crate) fn opencode_endpoint(&self) -> Result<(u16, String), String> {
        self.io
            .block_on(self.find_opencode_endpoint(false))?
            .ok_or_else(|| "OpenCode is offline. Refresh the runner checkout.".into())
    }

    pub(super) async fn find_opencode_endpoint(
        &self,
        ssh_probe: bool,
    ) -> Result<Option<(u16, String)>, String> {
        let state = match variable(self, "XDG_STATE_HOME").await? {
            Some(state) => state,
            None => format!(
                "{}/.local/state",
                variable(self, "HOME")
                    .await?
                    .ok_or("Missing VM home directory.")?
            ),
        };
        let path = format!("{state}/opencode/service.json");
        let (_channel, files) = self.sftp().await?;
        let service = service::Service::new(self, &files, &path)?;
        // A diagnostic master has no persisted checkout metadata to infer the host from.
        if ssh_probe {
            return service.endpoint_for(crate::remote::Host::Ssh).await;
        }
        match self.personal_destination() {
            Some(host) => service.personal_endpoint(host, &state).await.map(Some),
            _ => service.endpoint().await,
        }
    }

    pub(crate) fn read_opencode_config(&self, path: &str) -> Result<Option<String>, String> {
        if !valid_root(path) {
            return Err("Invalid VM OpenCode config path.".into());
        }
        self.io.block_on(async {
            let (_channel, files) = self.sftp().await?;
            match files.read(path).await {
                Ok(bytes) => String::from_utf8(bytes)
                    .map(Some)
                    .map_err(|e| format!("Invalid UTF-8 in {path}: {e}")),
                Err(error) => match files.try_exists(path).await {
                    Ok(false) => Ok(None),
                    Ok(true) => Err(format!("Could not read {path}: {error}")),
                    Err(stat) => Err(format!(
                        "Could not read {path}: {error}. Could not verify whether it exists: {stat}"
                    )),
                },
            }
        })
    }

    pub(crate) fn write_opencode_config(
        &self,
        path: &str,
        previous: Option<&str>,
        content: &str,
    ) -> Result<(), String> {
        if !valid_root(path) {
            return Err("Invalid VM OpenCode config path.".into());
        }
        let parent = std::path::Path::new(path)
            .parent()
            .and_then(|p| p.to_str())
            .ok_or("Invalid VM OpenCode config directory.")?;
        self.io.block_on(async {
            let mut flags = OpenFlags::WRITE;
            let mut attrs = FileAttributes::empty();
            if previous.is_none() {
                self.exec("mkdir", &["-p", "--", parent]).await?.text()?;
                // Never overwrite a file that appeared after the missing-file check.
                flags |= OpenFlags::CREATE | OpenFlags::EXCLUDE;
                attrs.permissions = Some(0o600);
            }
            let (_channel, files) = self.sftp().await?;
            async {
                let mut file = files
                    .open_with_flags_and_attributes(path, flags, attrs)
                    .await?;
                file.write_all(content.as_bytes()).await?;
                // Preserve the existing mode and only trim after the server confirms the writes.
                if previous.is_some_and(|old| old.len() > content.len()) {
                    file.flush().await?;
                    file.set_metadata(FileAttributes {
                        size: Some(content.len() as u64),
                        ..Default::default()
                    })
                    .await?;
                }
                file.close().await
            }
            .await
            .map_err(|error| format!("Could not write {path}: {error}"))
        })
    }
}

pub(in crate::remote) async fn prepare_runner(
    boat: &Boat,
    target: NativeTarget,
) -> Result<(), String> {
    if target.machine.host != crate::remote::Host::Boat {
        return Err("Boat runner setup cannot run on a personal SSH machine.".into());
    }
    let tunnel =
        ssh::runner_tunnel(boat, &target, crate::application::Store::default_path()).await?;
    tunnel
        .access
        .bounded(Duration::from_secs(180), prepare(&tunnel.access))
        .await
        .map_err(|e| {
            format!("OpenCode runner setup: {e} Choose Refresh checkout to retry on this VM.")
        })
}

async fn variable(access: &Access, name: &str) -> Result<Option<String>, String> {
    let reply = access.exec("printenv", &[name]).await?;
    if reply.code == 1 {
        return Ok(None);
    }
    let path = reply.text()?.trim_end_matches('\n');
    if path.is_empty() {
        return Ok(None);
    }
    valid_root(path)
        .then(|| Some(path.to_owned()))
        .ok_or_else(|| format!("Invalid {name} on the VM."))
}

async fn prepare(access: &Access) -> Result<(), String> {
    let (home, state) =
        tokio::try_join!(variable(access, "HOME"), variable(access, "XDG_STATE_HOME"))?;
    let home = home.ok_or("Missing VM home directory.")?;
    prepare_at(
        access,
        &home,
        &state.unwrap_or_else(|| format!("{home}/.local/state")),
    )
    .await
}

fn service_start_args<'a>(state_env: &'a str, binary: &'a str) -> [&'a str; 4] {
    [state_env, binary, "service", "start"]
}

async fn prepare_at(access: &Access, home: &str, state: &str) -> Result<(), String> {
    let registration = format!("{state}/opencode/service.json");
    let directory = format!("{home}/.local/lib/caelum/opencode/{VERSION}");
    let (_channel, files) = access.sftp().await?;
    let service = service::Service::new(access, &files, &registration)?;
    access
        .exec("mkdir", &["-p", "-m", "700", "--", &directory])
        .await?
        .text()?;
    let _exclusive = access.lock_file(&format!("{directory}/setup.lock")).await?;
    // Logins belong to the VM's own OpenCode service and are never copied from the
    // laptop. An already verified service keeps its current credentials and sessions.
    if service.verified_endpoint().await?.is_some() {
        return Ok(());
    }
    let binary = release::ensure(access, &directory).await?;
    let state_env = format!("XDG_STATE_HOME={state}");
    let args = service_start_args(&state_env, &binary);
    if access.exec("env", &args).await?.code != 0 {
        return Err(
            "OpenCode did not start a verified service. Check service status on the VM.".into(),
        );
    }
    if service.verified_endpoint().await?.is_none() {
        return Err(
            "OpenCode did not start a verified service. Check service status on the VM.".into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runner_startup_never_carries_laptop_openai_credentials() {
        assert_eq!(
            service_start_args("XDG_STATE_HOME=/state", "/bin/opencode"),
            ["XDG_STATE_HOME=/state", "/bin/opencode", "service", "start"]
        );
    }
}

#[cfg(test)]
mod personal_tests {
    use super::*;
    use crate::remote::{Host, MachineId};

    #[tokio::test]
    async fn boat_runner_setup_never_runs_for_a_personal_machine() {
        let boat = Boat {
            account_label: None,
            client: boat_sdk::Client::from_config(boat_sdk::Config::new("example-key").unwrap())
                .unwrap(),
            account: "account".into(),
        };
        let target = NativeTarget {
            machine: MachineId {
                host: Host::Ssh,
                account: String::new(),
                id: "ssh-fixture".into(),
            },
            repository: "remote-only".into(),
            checkout_root: "/home/user/remote-only".into(),
        };
        assert!(prepare_runner(&boat, target)
            .await
            .unwrap_err()
            .contains("personal SSH machine"));
    }
}

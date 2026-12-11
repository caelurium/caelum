use super::{ssh, Access, NativeTarget};
use crate::remote::{boat::Boat, checkout::valid_root};
use std::time::Duration;

mod auth;
mod release;
mod service;

const VERSION: &str = "2.4.2";

impl Access {
    pub(crate) fn opencode_endpoint(&self) -> Result<(u16, String), String> {
        self.io.block_on(async {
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
            let endpoint = service::Service::new(self, &files, &path)?
                .endpoint()
                .await
                .map_err(|e| match self.personal_destination() {
                    Some(name) => format!(
                        "{e} Repair or restart the compatible OpenCode service on {name}, then reconnect."
                    ),
                    None => e,
                })?;
            endpoint.ok_or_else(|| match self.personal_destination() {
                Some(name) => format!(
                    "OpenCode is not running on {name}. Start OpenCode there and keep its loopback service running, then reconnect."
                ),
                None => "OpenCode is offline. Refresh the runner checkout.".into(),
            })
        })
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
                Err(_) if !files.try_exists(path).await.unwrap_or(false) => Ok(None),
                Err(error) => Err(format!("Could not read {path}: {error}")),
            }
        })
    }

    pub(crate) fn write_opencode_config(&self, path: &str, content: &str) -> Result<(), String> {
        if !valid_root(path) {
            return Err("Invalid VM OpenCode config path.".into());
        }
        let parent = std::path::Path::new(path)
            .parent()
            .and_then(|p| p.to_str())
            .ok_or("Invalid VM OpenCode config directory.")?;
        self.io.block_on(async {
            self.exec("mkdir", &["-p", "--", parent]).await?.text()?;
            let (_channel, files) = self.sftp().await?;
            files
                .write(path, content.as_bytes())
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
    let local_oauth = auth::local_openai_oauth().await;
    if let Some((port, password)) = service.verified_endpoint().await? {
        let Some(payload) = &local_oauth else {
            return Ok(());
        };
        if !auth::sync_openai_oauth(port, &password, payload).await {
            return Ok(());
        }
        let binary = release::ensure(access, &directory).await?;
        let state_env = format!("XDG_STATE_HOME={state}");
        let _ = access
            .exec("env", &[&state_env, &binary, "service", "stop"])
            .await;
    }
    let binary = release::ensure(access, &directory).await?;
    let state_env = format!("XDG_STATE_HOME={state}");
    let args: Vec<&str> = if local_oauth.is_some() {
        vec![
            "-u",
            "OPENAI_API_KEY",
            &state_env,
            &binary,
            "service",
            "start",
        ]
    } else {
        vec![&state_env, &binary, "service", "start"]
    };
    if access.exec("env", &args).await?.code != 0 {
        return Err(
            "OpenCode did not start a verified service. Check service status on the VM.".into(),
        );
    }
    let Some((port, password)) = service.verified_endpoint().await? else {
        return Err(
            "OpenCode did not start a verified service. Check service status on the VM.".into(),
        );
    };
    if let Some(payload) = &local_oauth {
        auth::sync_openai_oauth(port, &password, payload).await;
    }
    Ok(())
}

#[cfg(test)]
mod personal_tests {
    use super::*;
    use crate::remote::{Host, MachineId};

    #[tokio::test]
    async fn boat_runner_setup_never_runs_for_a_personal_machine() {
        let boat = Boat {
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

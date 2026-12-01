use super::{ssh, Access, NativeTarget};
use crate::remote::{boat::Boat, checkout::valid_root};
use std::time::Duration;

pub(in crate::remote::native) mod paths;
mod release;
mod service;
mod worktrees;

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
            service::Service::new(self, &files, &path)?
                .endpoint()
                .await?
                .ok_or_else(|| "OpenCode is offline. Refresh the runner checkout.".into())
        })
    }
}

pub(in crate::remote) async fn prepare_runner(
    boat: &Boat,
    target: NativeTarget,
) -> Result<(), String> {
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
    if service.ready().await? {
        return Ok(());
    }
    let binary = release::ensure(access, &directory).await?;
    if access
        .exec(
            "env",
            &[
                &format!("XDG_STATE_HOME={state}"),
                &binary,
                "service",
                "start",
            ],
        )
        .await?
        .code
        != 0
        || !service.ready().await?
    {
        return Err(
            "OpenCode did not start a verified service. Check service status on the VM.".into(),
        );
    }
    Ok(())
}

use super::{Access, VERSION};
use crate::remote::Host;
use reqwest::{Client, Url};
use russh_sftp::client::SftpSession;
use serde::Deserialize;
use serde_json::Value;
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};
use tokio::io::AsyncReadExt;
use zeroize::Zeroizing;

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
struct Registration {
    pid: u32,
    version: String,
    url: String,
    password: String,
}

fn listener(value: &str) -> Result<SocketAddr, String> {
    let bad = "OpenCode must register a loopback HTTP listener.";
    let url = Url::parse(value).map_err(|_| bad)?;
    if url.scheme() != "http" || !url.username().is_empty() || url.password().is_some() {
        return Err(bad.into());
    }
    let ip: IpAddr = match url.host_str() {
        Some("localhost" | "127.0.0.1") => Ipv4Addr::LOCALHOST.into(),
        Some("[::1]") => Ipv6Addr::LOCALHOST.into(),
        _ => return Err(bad.into()),
    };
    Ok(SocketAddr::new(
        ip,
        url.port().filter(|p| *p > 0).ok_or(bad)?,
    ))
}

pub(super) struct Service<'a> {
    access: &'a Access,
    files: &'a SftpSession,
    path: &'a str,
    client: Client,
}

impl<'a> Service<'a> {
    pub(super) fn new(
        access: &'a Access,
        files: &'a SftpSession,
        path: &'a str,
    ) -> Result<Self, String> {
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(7))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            access,
            files,
            path,
            client,
        })
    }

    pub(super) async fn verified_endpoint(&self) -> Result<Option<(u16, String)>, String> {
        self.endpoint().await.map_err(|e| {
            format!("{e} Stop or repair the registered service on the VM before retrying.")
        })
    }

    /// A personal host owns its CLI, credentials and shared service. Only a missing
    /// registration or a dead process permits startup, never a failed verification.
    pub(super) async fn personal_endpoint(
        &self,
        host: &str,
        state: &str,
    ) -> Result<(u16, String), String> {
        let probe = || async {
            self.endpoint()
                .await
                .map_err(|e| format!("{e} Check `opencode service status` on {host}."))
        };
        if let Some(endpoint) = probe().await? {
            return Ok(endpoint);
        }

        // `service start` coordinates concurrent clients and waits for registration.
        // Always rediscover over SFTP rather than trusting a command's printed URL.
        let state_env = format!("XDG_STATE_HOME={state}");
        let start = self
            .access
            .exec("env", &[&state_env, "sh", "-c", include_str!("start.sh")])
            .await
            .map_err(|e| format!("Could not start OpenCode on {host}. {e}"))?;
        if let Some(endpoint) = probe().await? {
            return Ok(endpoint);
        }
        Err(match start.code {
            127 => format!("Install OpenCode v2 on {host} or add it to the SSH account’s PATH."),
            126 => format!("Upgrade OpenCode to v2 on {host}."),
            _ => format!("Could not start OpenCode on {host}. Run `opencode service start` there for details."),
        })
    }

    pub(super) async fn endpoint(&self) -> Result<Option<(u16, String)>, String> {
        self.endpoint_for(self.access.host_kind()).await
    }

    pub(super) async fn endpoint_for(&self, host: Host) -> Result<Option<(u16, String)>, String> {
        let unreadable = "Could not read the OpenCode service registration.";
        if !self
            .files
            .try_exists(self.path)
            .await
            .map_err(|_| unreadable)?
        {
            return Ok(None);
        }
        let file = self.files.open(self.path).await.map_err(|_| unreadable)?;
        let mut bytes = Zeroizing::new(Vec::new());
        file.take(65537)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| unreadable)?;
        if bytes.len() > 65536 {
            return Err(unreadable.into());
        }
        let reg: Registration = serde_json::from_slice(&bytes).map_err(|_| unreadable)?;
        if reg.pid == 0 || reg.pid > i32::MAX as u32 {
            return Err(unreadable.into());
        }
        if self
            .access
            .exec("kill", &["-0", &reg.pid.to_string()])
            .await?
            .code
            != 0
        {
            return Ok(None);
        }
        let local = self.access.forward(listener(&reg.url)?).await?;
        verify(&self.client, local, &reg, host).await?;
        Ok(Some((local, reg.password)))
    }
}

async fn read(client: &Client, port: u16, password: &str, path: &str) -> Result<Value, String> {
    let error = "Could not read the running OpenCode API over SSH.";
    let mut reply = client
        .get(format!("http://127.0.0.1:{port}{path}"))
        .basic_auth("opencode", Some(password))
        .send()
        .await
        .map_err(|_| error)?;
    if reply.status() != reqwest::StatusCode::OK {
        return Err(error.into());
    }
    let mut data = Vec::new();
    while let Some(chunk) = reply.chunk().await.map_err(|_| error)? {
        if data.len() + chunk.len() > 8 * 1024 * 1024 {
            return Err(error.into());
        }
        data.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&data).map_err(|_| error.into())
}

async fn verify(client: &Client, port: u16, reg: &Registration, host: Host) -> Result<(), String> {
    let info = read(client, port, &reg.password, "/api/info").await?;
    if info["pid"] != reg.pid || info["version"] != reg.version {
        return Err(
            "OpenCode registration and live service disagree on the PID or version.".into(),
        );
    }
    match host {
        Host::Boat if reg.version != VERSION => {
            return Err(format!("The OpenCode runner requires v{VERSION}."));
        }
        Host::Ssh if !semver::Version::parse(&reg.version).is_ok_and(|v| v.major == 2) => {
            return Err("This SSH connection requires OpenCode v2.".into());
        }
        _ => {}
    }
    let doc = read(client, port, &reg.password, "/openapi.json").await?;
    let paths = &doc["paths"];
    let create = &paths["/api/session"]["post"]["requestBody"]["content"]["application/json"]
        ["schema"]["properties"];
    let fields = [
        "id",
        "parentID",
        "permissions",
        "location",
        "model",
        "agent",
    ];
    let methods = [
        ("get", "/api/session"),
        ("get", "/api/session/{sessionID}"),
        ("post", "/api/session/{sessionID}/move"),
        ("post", "/api/session/{sessionID}/prompt"),
        ("get", "/api/session/{sessionID}/message"),
        ("get", "/api/event"),
    ];
    let login = [
        ("get", "/api/integration"),
        ("post", "/api/integration/{integrationID}/connect/oauth"),
        (
            "get",
            "/api/integration/{integrationID}/connect/oauth/{attemptID}",
        ),
    ];
    if !fields.iter().all(|k| create.get(k).is_some())
        || !methods.iter().all(|(m, p)| paths[p][m].is_object())
    {
        return Err("The running OpenCode service lacks the required session API.".into());
    }
    if host == Host::Boat && !login.iter().all(|(m, p)| paths[p][m].is_object()) {
        return Err("The VM's OpenCode service lacks the required login API.".into());
    }
    if !read(client, port, &reg.password, "/api/session?limit=1").await?["data"].is_array() {
        return Err("OpenCode did not return a session list.".into());
    }
    Ok(())
}

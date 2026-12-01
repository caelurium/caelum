use super::{Access, VERSION};
#[cfg(test)]
mod tests;

struct Release {
    architecture: &'static str,
    digest: &'static str,
}

impl Release {
    fn linux(machine: &str) -> Result<Self, String> {
        let (architecture, digest) = match machine.trim_end() {
            "Linux x86_64" => (
                "x64",
                "452912288f934d1771bd5bd0d8611ba3a6adc3db3ac3333c37facf373770ba66",
            ),
            "Linux aarch64" => (
                "arm64",
                "bf8d18dde87224629341ff398e76c7c17216b9b406affc728b6c1a5c136abf93",
            ),
            _ => return Err("This OpenCode runner needs a Linux x86_64 or arm64 VM.".into()),
        };
        Ok(Self {
            architecture,
            digest,
        })
    }

    async fn install(&self, access: &Access, stage: &str, destination: &str) -> Result<(), String> {
        let archive = format!("{stage}/release.tar.gz");
        let url = format!("https://github.com/anomalyco/opencode/releases/download/v{VERSION}/opencode-linux-{}.tar.gz", self.architecture);
        let fetched = access
            .exec(
                "curl",
                &[
                    "--disable",
                    "--fail",
                    "--silent",
                    "--location",
                    "--proto",
                    "=https",
                    "--proto-redir",
                    "=https",
                    "--max-time",
                    "90",
                    "--max-filesize",
                    "160000000",
                    "--output",
                    &archive,
                    &url,
                ],
            )
            .await?;
        if fetched.code != 0 {
            return Err("Could not download the release. Check disk space, curl and GitHub access on the VM.".into());
        }
        self.activate(access, stage, destination).await
    }

    async fn activate(
        &self,
        access: &Access,
        stage: &str,
        destination: &str,
    ) -> Result<(), String> {
        let archive = format!("{stage}/release.tar.gz");
        let hash = access.exec("sha256sum", &["--", &archive]).await?;
        if hash.text()?.split_ascii_whitespace().next() != Some(self.digest) {
            return Err(
                "OpenCode release checksum mismatch; the download was not installed.".into(),
            );
        }
        access
            .exec(
                "tar",
                &[
                    "-xzf",
                    &archive,
                    "-C",
                    stage,
                    "--no-same-owner",
                    "--no-same-permissions",
                    "--",
                    "opencode",
                ],
            )
            .await?
            .text()?;
        let candidate = format!("{stage}/opencode");
        access.exec("chmod", &["700", &candidate]).await?.text()?;
        if !compatible(access, &candidate).await? {
            return Err("The verified OpenCode executable cannot run on this VM image.".into());
        }
        access
            .exec("mv", &["-fT", "--", &candidate, destination])
            .await?
            .text()?;
        Ok(())
    }
}

async fn compatible(access: &Access, binary: &str) -> Result<bool, String> {
    let reply = access.exec(binary, &["--version"]).await?;
    Ok(reply.code == 0 && reply.text()?.trim_end() == format!("opencode v{VERSION}"))
}

pub(super) async fn ensure(access: &Access, directory: &str) -> Result<String, String> {
    let release = Release::linux(access.exec("uname", &["-sm"]).await?.text()?)?;
    let binary = format!("{directory}/opencode");
    for candidate in [binary.as_str(), "opencode"] {
        if compatible(access, candidate).await? {
            return Ok(candidate.into());
        }
    }
    let stage = format!("{directory}/stage-{}", uuid::Uuid::new_v4());
    access
        .exec("mkdir", &["-m", "700", "--", &stage])
        .await?
        .text()?;
    let result = release.install(access, &stage, &binary).await;
    let cleanup = access.exec("rm", &["-rf", "--", &stage]).await;
    result?;
    cleanup?.text()?;
    Ok(binary)
}

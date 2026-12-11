use super::Access;
use crate::remote::boat::checkout_quote as quote;
use std::{process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
};

/// Run a checkout preparation command. Git can stream a bundle directly to a
/// file; only piped stdout is collected. Dropping the future kills the child.
pub(super) async fn capped_output(
    mut command: Command,
    limit: usize,
) -> std::io::Result<std::process::Output> {
    let mut child = command.stderr(Stdio::piped()).kill_on_drop(true).spawn()?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take().expect("piped stderr");
    let mut bytes = Vec::new();
    let read = async {
        if let Some(stdout) = stdout {
            stdout
                .take(limit as u64 + 1)
                .read_to_end(&mut bytes)
                .await?;
            if bytes.len() > limit {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "command output exceeded the limit",
                ));
            }
        }
        Ok(())
    };
    let (status, (), stderr) =
        tokio::try_join!(child.wait(), read, super::read_diagnostic(stderr))?;
    Ok(std::process::Output {
        status,
        stdout: bytes,
        stderr,
    })
}

pub(in crate::remote::native) struct Output {
    pub code: i32,
    stdout: Vec<u8>,
}

impl Output {
    pub(in crate::remote::native) fn text(&self) -> Result<&str, String> {
        if self.code != 0 {
            return Err(format!("VM command exited with status {}.", self.code));
        }
        std::str::from_utf8(&self.stdout).map_err(|_| "Invalid VM command output.".into())
    }
}

impl Access {
    /// SSH transmits one command string. Quote each argument independently;
    /// callers supply executable names and literal arguments, never shell syntax.
    pub(in crate::remote::native) fn invocation(&self, program: &str, args: &[&str]) -> Command {
        let mut channel = self.channel(&[]);
        channel
            .arg(
                std::iter::once(program)
                    .chain(args.iter().copied())
                    .map(quote)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
            .stderr(Stdio::null());
        channel
    }

    pub(in crate::remote::native) async fn exec(
        &self,
        program: &str,
        args: &[&str],
    ) -> Result<Output, String> {
        self.bounded(Duration::from_secs(100), async {
            let mut child = self
                .invocation(program, args)
                .spawn()
                .map_err(|e| e.to_string())?;
            let mut stdout = child.stdout.take().expect("piped stdout").take(8193);
            let mut bytes = Vec::new();
            stdout
                .read_to_end(&mut bytes)
                .await
                .map_err(|e| e.to_string())?;
            if bytes.len() > 8192 {
                return Err("VM command output exceeded the limit.".into());
            }
            let code = child
                .wait()
                .await
                .map_err(|e| e.to_string())?
                .code()
                .filter(|c| *c != 255)
                .ok_or("VM command lost its SSH connection.")?;
            Ok(Output {
                code,
                stdout: bytes,
            })
        })
        .await
    }

    pub(in crate::remote::native) async fn lock_file(&self, path: &str) -> Result<Child, String> {
        let mut child = self
            .invocation("flock", &["--nonblock", path, "cat"])
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        handshake(&mut child).await.map_err(|_| {
            "Could not acquire the VM setup lock. Check for another setup in progress."
        })?;
        Ok(child)
    }
}

// cat echoes only after the SSH session (and, for flock, its exclusive lock)
// is established. Keeping stdin open ties its lifetime to the owning Child.
pub(super) async fn handshake(child: &mut Child) -> Result<(), String> {
    let echo = async {
        child
            .stdin
            .as_mut()
            .expect("piped stdin")
            .write_all(b"ready\n")
            .await?;
        let mut token = [0; 6];
        child
            .stdout
            .as_mut()
            .expect("piped stdout")
            .read_exact(&mut token)
            .await?;
        Ok::<_, std::io::Error>(&token == b"ready\n")
    };
    match tokio::time::timeout(Duration::from_secs(15), echo).await {
        Ok(Ok(true)) => Ok(()),
        _ => Err("SSH channel did not become ready.".into()),
    }
}

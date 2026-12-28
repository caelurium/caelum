use super::Access;
use crate::remote::shell::{quote, quote_args};
use std::{io, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::{Child, ChildStdin, Command},
};

pub(in crate::remote::native) async fn read_capped(
    stream: impl AsyncRead + Unpin,
    limit: usize,
    overflow: &'static str,
) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    stream
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .await?;
    if bytes.len() > limit {
        return Err(io::Error::new(io::ErrorKind::InvalidData, overflow));
    }
    Ok(bytes)
}

pub(in crate::remote::native) async fn send_input(
    stdin: Option<ChildStdin>,
    input: Option<&[u8]>,
) -> io::Result<()> {
    if let (Some(mut pipe), Some(bytes)) = (stdin, input) {
        pipe.write_all(bytes).await?;
    }
    Ok(())
}

/// Run a checkout preparation command. Git can stream a bundle directly to a
/// file; only piped stdout is collected. Dropping the future kills the child.
pub(super) async fn capped_output(
    mut command: Command,
    limit: usize,
) -> io::Result<std::process::Output> {
    let mut child = command.stderr(Stdio::piped()).kill_on_drop(true).spawn()?;
    collect(&mut child, None, limit, "command output exceeded the limit").await
}

pub(super) async fn collect(
    child: &mut Child,
    input: Option<&[u8]>,
    limit: usize,
    overflow: &'static str,
) -> io::Result<std::process::Output> {
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take().expect("piped stderr");
    let read = async {
        match stdout {
            Some(stream) => read_capped(stream, limit, overflow).await,
            None => Ok(Vec::new()),
        }
    };
    let ((), stdout, stderr, status) = tokio::try_join!(
        send_input(stdin, input),
        read,
        super::read_diagnostic(stderr),
        child.wait(),
    )?;
    Ok(std::process::Output {
        status,
        stdout,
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
    pub(in crate::remote::native) fn spawn_script(
        &self,
        script: &str,
        pipe_input: bool,
    ) -> io::Result<Child> {
        let mut command = self.channel(&[]);
        if pipe_input {
            command.stdin(Stdio::piped());
        }
        command
            .arg(format!("sh -c {} caelum-vm", quote(script)))
            .spawn()
    }

    /// SSH transmits one command string. Quote each argument independently;
    /// callers supply executable names and literal arguments, never shell syntax.
    pub(super) fn invocation<'a>(
        &self,
        args: impl Iterator<Item = &'a str> + Clone + 'a,
    ) -> Command {
        let mut channel = self.channel(&[]);
        channel
            .arg(quote_args(args).to_string())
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
                .invocation(std::iter::once(program).chain(args.iter().copied()))
                .spawn()
                .map_err(|e| e.to_string())?;
            let stdout = read_capped(
                child.stdout.take().expect("piped stdout"),
                8192,
                "VM command output exceeded the limit.",
            )
            .await
            .map_err(|e| e.to_string())?;
            let code = child
                .wait()
                .await
                .map_err(|e| e.to_string())?
                .code()
                .filter(|c| *c != 255)
                .ok_or("VM command lost its SSH connection.")?;
            Ok(Output { code, stdout })
        })
        .await
    }

    pub(in crate::remote::native) async fn lock_file(&self, path: &str) -> Result<Child, String> {
        let mut child = self
            .invocation(["flock", "--nonblock", path, "cat"].into_iter())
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

//! Verified SSH access for short-lived automation VMs. The owning session
//! keeps the authenticated master and its runtime alive until cleanup.

use super::{ssh, Access, NativeTarget};
use crate::remote::boat::checkout_quote as quote;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const MAX_TRANSCRIPT_BYTES: usize = 1024 * 1024;

pub(crate) struct Output {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

pub(crate) struct AutomationSession {
    tunnel: ssh::Tunnel,
    pub access: Arc<Access>,
    runtime: tokio::runtime::Runtime,
    transcript: Option<PathBuf>,
}

impl AutomationSession {
    pub(crate) fn open(
        target: &NativeTarget,
        parent: &Path,
        transcript: Option<&Path>,
    ) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| format!("Start automation VM runtime: {error}"))?;
        let tunnel = runtime
            .block_on(ssh::open(target, parent))
            .map_err(|error| format!("Open automation VM: {error}"))?;
        let access = tunnel.access.clone();
        Ok(Self {
            tunnel,
            access,
            runtime,
            transcript: transcript.map(Path::to_path_buf),
        })
    }

    pub(crate) fn exec(
        &self,
        script: &str,
        timeout: Duration,
        limit: usize,
    ) -> Result<Output, String> {
        self.exec_inner(script, timeout, limit, true)
    }

    pub(crate) fn exec_unrecorded(
        &self,
        script: &str,
        timeout: Duration,
        limit: usize,
    ) -> Result<Output, String> {
        self.exec_inner(script, timeout, limit, false)
    }

    fn exec_inner(
        &self,
        script: &str,
        timeout: Duration,
        limit: usize,
        record: bool,
    ) -> Result<Output, String> {
        let result = self
            .runtime
            .block_on(run(&self.access, script, timeout, limit, None));
        if record {
            if let Ok(output) = &result {
                self.record(output);
            }
        }
        result
    }

    pub(crate) fn write(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        let parent = std::path::Path::new(path)
            .parent()
            .and_then(Path::to_str)
            .ok_or("Invalid automation VM file path.")?;
        let script = format!(
            "umask 077; mkdir -p -- {} && cat > {}",
            quote(parent),
            quote(path)
        );
        let output = self.runtime.block_on(run(
            &self.access,
            &script,
            Duration::from_secs(30),
            1024,
            Some(bytes),
        ))?;
        if output.code != 0 {
            return Err(format!(
                "Could not write the automation VM file: {}",
                diagnostic(&output.stderr)
            ));
        }
        Ok(())
    }

    pub(crate) fn remove(&self, path: &str) {
        let script = format!("rm -rf -- {}", quote(path));
        let _ = self.runtime.block_on(run(
            &self.access,
            &script,
            Duration::from_secs(20),
            1024,
            None,
        ));
    }

    fn record(&self, output: &Output) {
        let Some(path) = &self.transcript else {
            return;
        };
        if !provider_events(&output.stdout) {
            return;
        }
        let _ = append_bounded(path, &output.stdout, MAX_TRANSCRIPT_BYTES);
    }
}

async fn run(
    access: &Access,
    script: &str,
    timeout: Duration,
    limit: usize,
    input: Option<&[u8]>,
) -> Result<Output, String> {
    if !access.live.load(std::sync::atomic::Ordering::Acquire) {
        return Err("The automation VM connection closed.".into());
    }
    let mut command = access.channel(&[]);
    command
        .arg(format!("sh -c {} caelum-vm", quote(script)))
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    let mut child = command
        .spawn()
        .map_err(|error| format!("Start automation VM command: {error}"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or("Automation VM stdout unavailable.")?;
    let stderr = child
        .stderr
        .take()
        .ok_or("Automation VM stderr unavailable.")?;
    let result = tokio::select! {
        _ = async {
            while !crate::automations::cancellation::requested(){
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        } => None,
        result = tokio::time::timeout(timeout, async {
        let mut stdin = child.stdin.take();
        let send = async move {
            if let (Some(pipe), Some(bytes)) = (&mut stdin, input) {
                pipe.write_all(bytes).await?;
            }
            Ok::<_, std::io::Error>(())
        };
        let read_stdout = read_limited(stdout, limit, true);
        let read_stderr = read_limited(stderr, 64 * 1024, false);
        let ((), stdout, stderr) = tokio::try_join!(send, read_stdout, read_stderr)?;
        let status = child.wait().await?;
        Ok::<_, std::io::Error>((status.code().unwrap_or(-1), stdout, stderr))
    }) => Some(result),
    };
    let Some(result) = result else {
        let _ = child.kill().await;
        return Err("Automation cancelled.".into());
    };
    match result {
        Ok(Ok((code, stdout, stderr))) => Ok(Output {
            code,
            stdout,
            stderr,
        }),
        Ok(Err(error)) => {
            let _ = child.kill().await;
            Err(format!("Automation VM command failed: {error}"))
        }
        Err(_) => {
            let _ = child.kill().await;
            Err("The automation VM command timed out.".into())
        }
    }
}

async fn read_limited(
    mut stream: impl tokio::io::AsyncRead + Unpin,
    limit: usize,
    required: bool,
) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        if bytes.len() + read > limit {
            return if required {
                Err(std::io::Error::other(
                    "Automation VM output exceeded the safety limit.",
                ))
            } else {
                Ok(bytes)
            };
        }
        bytes.extend_from_slice(&chunk[..read]);
    }
    Ok(bytes)
}

fn provider_events(stdout: &[u8]) -> bool {
    let text = String::from_utf8_lossy(stdout);
    text.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with('{') && (line.contains("\"type\"") || line.contains("\"event\""))
    })
}

fn append_bounded(path: &Path, bytes: &[u8], limit: usize) -> std::io::Result<()> {
    let mut chunk = &bytes[bytes.len().saturating_sub(limit)..];
    while !chunk.is_empty() && std::str::from_utf8(chunk).is_err() && chunk.len() > 1 {
        chunk = &chunk[1..];
    }
    let existing = fs::read(path).unwrap_or_default();
    let mut combined = existing;
    combined.extend_from_slice(chunk);
    if combined.len() > limit {
        let mut start = combined.len() - limit;
        while start < combined.len() && std::str::from_utf8(&combined[start..]).is_err() {
            start += 1;
        }
        combined.drain(..start);
    }
    if combined.last().is_some_and(|byte| *byte != b'\n') {
        combined.push(b'\n');
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(&combined)?;
    file.sync_all()
}

pub(crate) fn delete_environment(name: &str) -> Result<(), String> {
    let name = name.to_owned();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    runtime.block_on(async move {
        let delete = async {
            let boat = crate::remote::credentials::saved().await?.boat;
            let environments = boat
                .client
                .environments(None)
                .await
                .map_err(|error| error.to_string())?;
            if let Some(environment) = environments
                .environments
                .into_iter()
                .find(|environment| environment.name == name)
            {
                boat.client
                    .delete_environment(&environment.id)
                    .await
                    .map_err(|error| error.to_string())?;
            }
            Ok(())
        };
        tokio::time::timeout(Duration::from_secs(60), delete)
            .await
            .map_err(|_| "Boat did not delete the automation environment in time.".to_owned())?
    })
}

pub(crate) fn diagnostic(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .rev()
        .take(4)
        .collect::<Vec<_>>();
    lines.reverse();
    let text = lines.join(" ");
    if text.len() > 2_048 {
        format!("{}…", &text[..text.floor_char_boundary(2_048)])
    } else {
        text
    }
}

impl Drop for AutomationSession {
    fn drop(&mut self) {
        self.access.close();
        let _ = &self.tunnel;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_are_bounded_and_strip_empty_lines() {
        let mut stderr = b"\n\nfailure detail\n".to_vec();
        stderr.extend(std::iter::repeat_n(b'x', 4_000));
        let text = diagnostic(&stderr);
        assert!(text.starts_with("failure detail"));
        assert!(text.len() <= 2_048 + '…'.len_utf8());
    }

    #[test]
    fn provider_events_ignore_install_and_artifact_output() {
        assert!(provider_events(
            b"warning\n{\"type\":\"thread.started\",\"thread_id\":\"t1\"}\n"
        ));
        assert!(provider_events(
            b"{\"event\":\"result\",\"result\":{\"status\":\"SUCCESS\"}}\n"
        ));
        assert!(!provider_events(b"/home/user/.local/bin/codex\n"));
        assert!(!provider_events(b"diff --git a/a b/a\n"));
    }

    #[test]
    fn transcripts_keep_only_the_bounded_tail() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("provider.jsonl");
        append_bounded(&path, b"{\"type\":\"one\"}\n", 64).unwrap();
        append_bounded(&path, b"{\"type\":\"two\"}\n", 64).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("two"));
        append_bounded(&path, &[b'x'; 200], 64).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.len() <= 65);
        assert!(text.ends_with('\n'));
    }
}

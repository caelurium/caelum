//! One local listener per provider endpoint on this verified SSH master.
use super::Access;
use std::{
    net::{Ipv4Addr, SocketAddr},
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::{
    io::{copy, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    process::{Child, Command},
    sync::{mpsc, watch},
    time::timeout,
};

impl Access {
    pub(in crate::remote::native) async fn forward(
        &self,
        remote: SocketAddr,
    ) -> Result<u16, String> {
        if !remote.ip().is_loopback() || remote.port() == 0 {
            return Err("Expected a VM loopback listener.".into());
        }
        // Serialize lookup and local bind, never the lifetime of a connection.
        let mut ports = self.forwards.lock().await;
        let closing = self.shutdown.subscribe();
        if *closing.borrow() {
            return Err("The SSH connection closed.".into());
        }
        if let Some(port) = ports.get(&remote) {
            return Ok(*port);
        }
        if ports.len() >= 8 {
            return Err("The provider listener has changed repeatedly. Reconnect over SSH.".into());
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|e| e.to_string())?;
        let local = listener.local_addr().map_err(|e| e.to_string())?.port();
        ports.insert(remote, local);

        let mut command = self.channel(&["-W", &remote.to_string()]);
        command.stdin(Stdio::piped()).stderr(Stdio::null());
        let forwards = self.forwards.clone();
        let live = self.live.clone();
        self.io.spawn(async move {
            listen(listener, command, &live, closing).await;
            forwards.lock().await.remove(&remote);
        });
        Ok(local)
    }
}

async fn listen(
    listener: TcpListener,
    mut command: Command,
    live: &AtomicBool,
    mut closing: watch::Receiver<bool>,
) {
    let (failed, mut failures) = mpsc::channel(1);
    // Dropping the sender retires every connection on this listener, including
    // when the master closes or a single ssh -W reports a stale endpoint.
    let (retired, _) = watch::channel(());
    while !*closing.borrow() {
        let accepted = tokio::select! {
            _ = closing.changed() => break,
            _ = failures.recv() => break,
            accepted = listener.accept() => accepted,
        };
        let Ok((stream, _)) = accepted else { break };
        if !live.load(Ordering::Acquire) {
            break;
        }
        let Ok(child) = command.spawn() else { break };
        tokio::spawn(relay(stream, child, retired.subscribe(), failed.clone()));
    }
}

async fn relay(
    mut stream: TcpStream,
    mut child: Child,
    mut retiring: watch::Receiver<()>,
    failed: mpsc::Sender<()>,
) {
    const DRAIN_TIMEOUT: Duration = Duration::from_secs(3);
    let mut stdin = child.stdin.take().expect("piped stdin");
    let mut stdout = child.stdout.take().expect("piped stdout");
    let (mut reader, mut writer) = stream.split();
    let transfer = async {
        let upload = async {
            copy(&mut reader, &mut stdin).await?;
            stdin.shutdown().await
        };
        let download = copy(&mut stdout, &mut writer);
        tokio::pin!(download);
        tokio::select! {
            result = &mut download => result,
            result = upload => {
                result?;
                download.await
            }
        }
    };
    tokio::pin!(transfer);
    let status = tokio::select! {
        _ = retiring.changed() => None,
        status = child.wait() => {
            // ssh -W can exit with the last HTTP response still buffered in stdout.
            let _ = timeout(DRAIN_TIMEOUT, &mut transfer).await;
            Some(status)
        }
        result = &mut transfer => {
            if result.is_ok() {
                timeout(DRAIN_TIMEOUT, child.wait()).await.ok()
            } else {
                None
            }
        }
    };
    match status {
        Some(Ok(status)) if status.success() => {}
        Some(_) => {
            let _ = failed.try_send(());
        }
        None => {
            let _ = child.kill().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn forwards_are_shared_bounded_and_closed_with_the_master() {
        let access = Access::new("control".into(), "fixture.invalid".into(), "/repo".into());
        let endpoint = |port| SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        assert!(access.forward(endpoint(0)).await.is_err());
        assert!(access.forward(([192, 0, 2, 1], 80).into()).await.is_err());
        let (first, other) =
            tokio::try_join!(access.forward(endpoint(1)), access.forward(endpoint(1))).unwrap();
        assert_eq!(first, other);
        for port in 2..=8 {
            assert_ne!(first, access.forward(endpoint(port)).await.unwrap());
        }
        assert!(access.forward(endpoint(9)).await.is_err());
        assert_eq!(first, access.forward(endpoint(1)).await.unwrap());
        access.close();
        assert!(access.forward(endpoint(1)).await.is_err());
    }
}

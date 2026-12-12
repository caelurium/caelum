use std::{future::Future, sync::mpsc};

/// A cancellable SSH operation. Dropping the request cancels the operation and
/// drops its OpenSSH master. The desktop is woken when a result is available.
#[derive(Debug)]
pub struct SshRequest<T> {
    receiver: mpsc::Receiver<Result<T, String>>,
    _cancel: tokio::sync::oneshot::Sender<()>,
}

impl<T: Send + 'static> SshRequest<T> {
    pub(super) fn start(
        name: &'static str,
        work: impl Future<Output = Result<T, String>> + Send + 'static,
        wake: impl FnOnce() + Send + 'static,
    ) -> Result<Self, String> {
        Self::with_updates(name, |_| work, wake)
    }

    /// A monitor can publish readings while keeping its verified master open.
    /// Bound the mailbox even if the desktop stops consuming updates.
    pub(super) fn with_updates<F>(
        name: &'static str,
        work: impl FnOnce(mpsc::SyncSender<Result<T, String>>) -> F,
        wake: impl FnOnce() + Send + 'static,
    ) -> Result<Self, String>
    where
        F: Future<Output = Result<T, String>> + Send + 'static,
    {
        let (send, receiver) = mpsc::sync_channel(1);
        let work = work(send.clone());
        let (cancel, cancelled) = tokio::sync::oneshot::channel();
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let result = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| format!("Could not start the SSH operation: {e}"))
                    .and_then(|runtime| {
                        runtime.block_on(async {
                            tokio::select! {
                                biased;
                                _ = cancelled => Err("SSH operation cancelled.".into()),
                                result = work => result,
                            }
                        })
                    });
                if send.send(result).is_ok() {
                    wake();
                }
            })
            .map_err(|e| format!("Could not start the SSH operation: {e}"))?;
        Ok(Self {
            receiver,
            _cancel: cancel,
        })
    }

    /// `None` means the operation is still pending.
    pub fn try_recv(&self) -> Option<Result<T, String>> {
        match self.receiver.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(
                "SSH operation stopped before returning a result.".into(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn leaving_while_a_request_is_running_drops_its_operation() {
        let (ready, started) = mpsc::channel();
        let (guard, stopped) = mpsc::channel::<()>();
        let request = SshRequest::start(
            "ssh-request-test",
            async move {
                let _guard = guard;
                ready.send(()).unwrap();
                std::future::pending::<Result<(), String>>().await
            },
            || {},
        )
        .unwrap();
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(request);
        assert_eq!(
            stopped.recv_timeout(Duration::from_secs(5)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn a_disconnected_request_reports_an_error_instead_of_pending() {
        let (sender, receiver) = mpsc::channel();
        drop(sender);
        let request = SshRequest::<()> {
            receiver,
            _cancel: tokio::sync::oneshot::channel().0,
        };
        assert!(matches!(request.try_recv(), Some(Err(error)) if !error.is_empty()));
    }
}

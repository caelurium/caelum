//! One JSON-RPC message per text frame; the provider's existing request IDs,
//! events, approvals and questions are independent of its local/remote transport.
use super::{
    transport::{Messages, Writer},
    CodexError,
};
use crate::remote::native::Access;
use futures_util::{SinkExt, StreamExt};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, LazyLock,
};
use tokio::{
    runtime::{Handle, Runtime},
    sync::{mpsc, watch},
};
use tokio_tungstenite::{
    tungstenite::{
        client::IntoClientRequest,
        protocol::{frame::coding::CloseCode, WebSocketConfig},
        Message,
    },
    MaybeTlsStream, WebSocketStream,
};

pub(super) type Outgoing = (String, std::sync::mpsc::Sender<Result<(), String>>);

pub(super) fn open(access: &Access, url: &str) -> Result<(Writer, Messages), CodexError> {
    connect(&access.io, access.live.clone(), url, None)
}

pub(super) fn local(
    url: &str,
    token: &str,
    live: Arc<AtomicBool>,
) -> Result<(Writer, Messages), CodexError> {
    // Local callers include the synchronous CLI and short-lived command workers.
    // The socket pump must outlive the runtime (if any) that opened the project.
    static IO: LazyLock<Runtime> = LazyLock::new(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("caelum-codex")
            .enable_all()
            .build()
            .expect("start Codex WebSocket runtime")
    });
    connect(IO.handle(), live, url, Some(token))
}

fn connect(
    io: &Handle,
    live: Arc<AtomicBool>,
    url: &str,
    token: Option<&str>,
) -> Result<(Writer, Messages), CodexError> {
    let mut request = url
        .into_client_request()
        .map_err(|e| CodexError::Transport(e.to_string()))?;
    let name = if let Some(token) = token {
        let mut auth = format!("Bearer {token}")
            .parse::<tokio_tungstenite::tungstenite::http::HeaderValue>()
            .map_err(|_| CodexError::Transport("Invalid Codex capability token".into()))?;
        auth.set_sensitive(true);
        request.headers_mut().insert("Authorization", auth);
        "Local"
    } else {
        "VM"
    };
    // A full thread/turns/list page can contain the entire output of a long session.
    let config = WebSocketConfig::default()
        .max_message_size(None)
        .max_frame_size(None);
    let (mut ws, _) = io
        .block_on(async {
            tokio::time::timeout(
                std::time::Duration::from_secs(10),
                tokio_tungstenite::connect_async_with_config(request, Some(config), true),
            )
            .await
        })
        .map_err(|_| CodexError::Transport(format!("{name} Codex WebSocket handshake timed out.")))?
        .map_err(|e| {
            CodexError::Transport(format!("{name} Codex WebSocket handshake failed: {e}"))
        })?;
    let (tx, mut rx) = mpsc::channel::<Outgoing>(128);
    let (stop, mut closing) = watch::channel(false);
    let (input_tx, mut input) = mpsc::channel::<std::io::Result<String>>(128);
    let writer = Writer {
        tx,
        stop,
        live: live.clone(),
    };
    io.spawn(async move {
        // A stalled write or a full input queue must not block provider drop.
        let failure = tokio::select! {
            biased;
            _ = closing.changed() => None,
            result = pump(&mut ws, &live, &mut rx, &input_tx) => result,
        };
        drop(rx);
        if let Some(error) = failure {
            let _ = input_tx.send(Err(std::io::Error::other(error))).await;
        } else {
            drop(input_tx);
            let _ = ws.close(None).await;
        }
    });
    Ok((
        writer,
        Box::new(std::iter::from_fn(move || input.blocking_recv())),
    ))
}

async fn pump(
    ws: &mut WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
    live: &AtomicBool,
    outgoing: &mut mpsc::Receiver<Outgoing>,
    incoming: &mpsc::Sender<std::io::Result<String>>,
) -> Option<String> {
    loop {
        tokio::select! {
            msg = outgoing.recv() => {
                let (text, delivered) = msg?;
                if !live.load(Ordering::Acquire) {
                    let _ = delivered.send(Err("Codex WebSocket closed.".into()));
                    return None;
                }
                if let Err(error) = ws.send(Message::Text(text.into())).await {
                    let message = format!("Codex WebSocket write failed: {error}");
                    let _ = delivered.send(Err(message.clone()));
                    return Some(message);
                }
                let _ = delivered.send(Ok(()));
            }
            msg = ws.next() => match msg {
                Some(Ok(Message::Text(s))) => incoming.send(Ok(s.to_string())).await.ok()?,
                Some(Ok(Message::Ping(_))) => if ws.flush().await.is_err() {
                    return Some("Codex WebSocket closed while replying to ping.".into());
                },
                Some(Ok(Message::Pong(_))) => {},
                Some(Ok(Message::Close(Some(frame)))) if frame.code != CloseCode::Normal => {
                    return Some(format!("Codex WebSocket closed: {frame}"));
                }
                Some(Ok(Message::Close(_))) | None => return None,
                Some(Ok(_)) => return Some("Codex WebSocket received an unsupported frame.".into()),
                Some(Err(error)) => return Some(format!("Codex WebSocket read failed: {error}")),
            },
        }
    }
}

//! Local desktop control surface. Only `poll` touches the live workspace.
mod boat;
mod routes;
pub use routes::group_schema;
mod ssh;
pub use ssh::ssh_schema;
#[cfg(test)]
mod tests;

use caelum_core::application::Workspace;
use futures_util::stream;
use http_body_util::{combinators::UnsyncBoxBody, BodyExt, Full, Limited, StreamBody};
use hyper::{
    body::{Bytes, Frame, Incoming},
    server::conn::http1,
    service::service_fn,
    Request, Response,
};
use hyper_util::rt::TokioIo;
use serde_json::{json, Value};
use std::{
    convert::Infallible,
    fs,
    io::{self, Write},
    net::TcpListener,
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::Arc,
    thread,
    time::Duration,
};
use tokio::sync::{mpsc, oneshot, watch, Semaphore};
use uuid::Uuid;

type Body = UnsyncBoxBody<Bytes, Infallible>;
type Reply = (u16, Value);

type Call = Box<dyn FnOnce(&mut Workspace) -> bool + Send>;

struct Endpoint {
    authorization: String,
    calls: mpsc::Sender<Call>,
    wake: Box<dyn Fn() + Send + Sync>,
    changes: watch::Sender<()>,
}

pub struct Server {
    path: PathBuf,
    calls: mpsc::Receiver<Call>,
    changes: watch::Sender<()>,
    shutdown: Option<oneshot::Sender<()>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Server {
    pub fn start(path: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> io::Result<Self> {
        let socket = TcpListener::bind(("127.0.0.1", 0))?;
        socket.set_nonblocking(true)?;
        let port = socket.local_addr()?.port();
        let token = Uuid::new_v4().simple().to_string();
        let (tx, calls) = mpsc::channel(16);
        let (changes, _) = watch::channel(());
        let endpoint = Arc::new(Endpoint {
            authorization: format!("Bearer {token}"),
            calls: tx,
            wake: Box::new(wake),
            changes: changes.clone(),
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let listener = {
            let _guard = runtime.enter();
            tokio::net::TcpListener::from_std(socket)?
        };
        let (shutdown, mut stop) = oneshot::channel();
        let worker = thread::Builder::new()
            .name("caelum-api".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let limit = Arc::new(Semaphore::new(32));
                    loop {
                        let socket = tokio::select! {
                            _ = &mut stop => break,
                            socket = listener.accept() => socket,
                        };
                        let Ok((socket, _)) = socket else { break };
                        let Ok(permit) = limit.clone().try_acquire_owned() else {
                            continue;
                        };
                        let endpoint = endpoint.clone();
                        tokio::spawn(async move {
                            let _permit = permit;
                            let service = service_fn(move |req| {
                                let endpoint = endpoint.clone();
                                async move { Ok::<_, Infallible>(endpoint.handle(req).await) }
                            });
                            let _ = http1::Builder::new()
                                .timer(hyper_util::rt::TokioTimer::new())
                                .header_read_timeout(Duration::from_secs(5))
                                .keep_alive(false)
                                .serve_connection(TokioIo::new(socket), service)
                                .await;
                        });
                    }
                });
            })?;
        let temp = path.with_extension(Uuid::new_v4().simple().to_string());
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&temp)?;
        let record = json!({"port":port,"token":token});
        if let Err(error) = write!(file, "{record}").and_then(|_| fs::rename(&temp, &path)) {
            let _ = fs::remove_file(temp);
            return Err(error);
        }
        Ok(Self {
            path,
            calls,
            changes,
            shutdown: Some(shutdown),
            worker: Some(worker),
        })
    }

    pub fn poll(&mut self, workspace: &mut Workspace, had_events: bool) -> bool {
        let mut changed = false;
        for _ in 0..self.calls.max_capacity() {
            let Ok(call) = self.calls.try_recv() else {
                break;
            };
            changed |= call(workspace);
        }
        if changed || had_events {
            let _ = self.changes.send(());
        }
        changed
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        self.shutdown.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn response(code: u16, value: Value) -> Response<Body> {
    Response::builder()
        .status(code)
        .header("content-type", "application/json")
        .header("cache-control", "no-store")
        .body(Full::new(Bytes::from(value.to_string())).boxed_unsync())
        .unwrap()
}

impl Endpoint {
    // Keep network waits off the UI thread. A timed-out request cannot later
    // allocate a session just because Desktop resumed polling.
    async fn workspace<T: Send + 'static>(
        &self,
        changed: impl FnOnce(&T) -> bool + Send + 'static,
        run: impl FnOnce(&mut Workspace) -> Result<T, Reply> + Send + 'static,
    ) -> Result<T, Reply> {
        let (reply, result) = oneshot::channel();
        let call: Call = Box::new(move |app| {
            if reply.is_closed() {
                return false;
            }
            let value = if app.restored() {
                run(app)
            } else {
                Err(routes::error(503, "Restoring workspace"))
            };
            let changed = value.as_ref().is_ok_and(changed);
            let _ = reply.send(value);
            changed
        });
        self.calls
            .try_send(call)
            .map_err(|_| routes::error(503, "Workspace busy"))?;
        (self.wake)();
        tokio::time::timeout(Duration::from_secs(10), result)
            .await
            .ok()
            .and_then(Result::ok)
            .ok_or_else(|| routes::error(504, "Workspace did not respond"))?
    }

    async fn handle(&self, req: Request<Incoming>) -> Response<Body> {
        if req.headers().contains_key("origin")
            || req
                .headers()
                .get("authorization")
                .is_none_or(|v| v != self.authorization.as_str())
        {
            return response(401, json!({"error":"Unauthorized"}));
        }
        let (parts, body) = req.into_parts();
        if parts.method == "GET" {
            match parts.uri.path() {
                "/api/events" => return self.events(),
                "/openapi.json" => return response(200, routes::spec()),
                "/api/info" => return response(200, json!({"version":env!("CARGO_PKG_VERSION")})),
                _ => {}
            }
        }
        let body = Limited::new(body, 256 * 1024).collect();
        let Ok(Ok(data)) = tokio::time::timeout(Duration::from_secs(5), body).await else {
            return response(413, json!({"error":"Body too large or incomplete"}));
        };
        let bytes = data.to_bytes();
        if parts.method == "POST" && parts.uri.path().starts_with("/api/ssh/") {
            let result =
                tokio::time::timeout(Duration::from_secs(90), self.ssh(parts.uri.path(), &bytes))
                    .await;
            let (code, value) = match result {
                Ok(Ok(reply) | Err(reply)) => reply,
                Err(_) => routes::error(504, "SSH request timed out. Check the machine and list worktrees or sessions before retrying."),
            };
            return response(code, value);
        }
        let request = match routes::Request::parse(&parts.method, &parts.uri, &bytes) {
            Ok(request) => request,
            Err((code, reason)) => return response(code, reason),
        };
        let mutation = parts.method == "POST";
        let operation = match &request {
            routes::Request::SaveSsh(machine, name, group) => Some(
                self.save_ssh_group(machine.clone(), name.clone(), group.clone())
                    .await,
            ),
            routes::Request::Projects(id, projects) => {
                Some(self.update_projects(*id, projects.clone()).await)
            }
            routes::Request::Archive(id, archived) => Some(self.archive(*id, *archived).await),
            _ => None,
        };
        if let Some(result) = operation {
            let (code, body) = result.unwrap_or_else(|e| e);
            return response(code, body);
        }
        let (code, value) = self
            .workspace(
                move |reply: &Reply| matches!(reply.0, 201 | 202) || (mutation && reply.0 == 200),
                move |app| Ok(request.apply(app)),
            )
            .await
            .unwrap_or_else(|e| e);
        response(code, value)
    }

    fn events(&self) -> Response<Body> {
        let mut rx = self.changes.subscribe();
        rx.mark_changed();
        let stream = stream::unfold(rx, |mut rx| async move {
            rx.changed().await.ok()?;
            let frame = Frame::data(Bytes::from_static(b"event: change\ndata: {}\n\n"));
            Some((Ok::<_, Infallible>(frame), rx))
        });
        Response::builder()
            .header("content-type", "text/event-stream")
            .header("cache-control", "no-store")
            .body(StreamBody::new(stream).boxed_unsync())
            .unwrap()
    }
}

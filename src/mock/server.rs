//! A project-local, explicitly started HTTP/1 mock. The running snapshot
//! contains only the selected response samples. No incoming content is saved.
mod routes;
#[cfg(test)]
mod tests;

use futures_util::{StreamExt, stream::FuturesUnordered};
use http_body_util::{BodyExt, Full};
use hyper::{
    Method, Request, Response,
    body::{Body, Bytes, Incoming},
    header::{HOST, ORIGIN},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use routes::Table;
use std::{
    collections::VecDeque,
    convert::Infallible,
    future::poll_fn,
    sync::{Arc, Mutex, Weak},
    task::Poll,
    time::{Duration, Instant},
};
use tokio::{
    net::TcpListener,
    runtime::Handle,
    task::JoinHandle,
    time::{sleep, timeout},
};

const MAX_REQUEST: usize = 1024 * 1024;
const CONNECTIONS: usize = 16;
const RECENT: usize = 50;

#[derive(Clone, Debug)]
pub(super) struct Route {
    pub id: String,
    pub method: String,
    pub path: String,
    pub status: u16,
    pub delay_ms: u64,
    pub body: String,
}

#[derive(Clone, Debug)]
pub(super) struct Hit {
    pub id: String,
    pub method: String,
    pub path: String,
    pub status: u16,
    pub elapsed_ms: u64,
    pub created: u64,
}

#[derive(Default)]
struct Log {
    recent: VecDeque<Hit>,
    total: usize,
}

pub(super) struct Service {
    origin: String,
    log: Arc<Mutex<Log>>,
    table: Arc<Table>,
    // Only the owner keeps a strong reference while accept is pending.
    _listener: Arc<TcpListener>,
    worker: JoinHandle<()>,
}

impl Drop for Service {
    fn drop(&mut self) {
        // All connections including delayed responses live in this one task.
        self.worker.abort();
    }
}

impl Service {
    pub fn origin(&self) -> &str {
        &self.origin
    }

    pub fn route_url(&self, route: &Route) -> String {
        format!("{}{}", self.origin(), self.table.sample_path(route))
    }

    pub fn total(&self) -> usize {
        self.log.lock().unwrap().total
    }

    pub fn recent(&self) -> Vec<Hit> {
        self.log.lock().unwrap().recent.iter().cloned().collect()
    }

    pub fn clear(&self) {
        self.log.lock().unwrap().recent.clear();
    }
}

pub(super) fn validate(routes: &[Route]) -> Result<(), String> {
    routes::patterns(routes).map(drop)
}

pub(super) fn validate_path(path: &str) -> Result<(), String> {
    routes::Pattern::parse(path).map(drop)
}

pub(super) fn start(
    rt: &Handle,
    routes: Vec<Route>,
    wake: impl Fn() + Send + Sync + 'static,
) -> Result<Service, String> {
    let table = Arc::new(Table::new(routes)?);
    let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
    let addr = socket.local_addr().map_err(|e| e.to_string())?;
    socket.set_nonblocking(true).map_err(|e| e.to_string())?;
    let _entered = rt.enter();
    let listener = Arc::new(TcpListener::from_std(socket).map_err(|e| e.to_string())?);
    let origin = format!("http://{addr}");
    let log = Arc::new(Mutex::new(Log::default()));
    let server = Server {
        host: addr.to_string(),
        origin: origin.clone(),
        table: table.clone(),
        log: log.clone(),
    };
    let worker = rt.spawn(server.run(Arc::downgrade(&listener), wake));
    Ok(Service {
        origin,
        log,
        table,
        _listener: listener,
        worker,
    })
}

struct Server {
    host: String,
    origin: String,
    table: Arc<Table>,
    log: Arc<Mutex<Log>>,
}

type Reply = Response<Full<Bytes>>;

struct Rejection {
    status: u16,
    body: &'static [u8],
    allow: Option<String>,
}

impl Rejection {
    fn new(status: u16, body: &'static [u8]) -> Self {
        Self {
            status,
            body,
            allow: None,
        }
    }
}

impl Server {
    async fn run(self, listener: Weak<TcpListener>, wake: impl Fn() + Send + Sync) {
        let mut pending = FuturesUnordered::new();
        let mut notify = false;
        let mut announced = 0;
        let mut next = tokio::time::Instant::now();
        loop {
            // A bounded set of connections applies backpressure at accept.
            let accept = poll_fn(|cx| match listener.upgrade() {
                Some(socket) => socket.poll_accept(cx).map(Some),
                None => Poll::Ready(None),
            });
            tokio::select! {
                accepted = accept, if pending.len() < CONNECTIONS => match accepted {
                    None => break,
                    Some(Err(_)) => sleep(Duration::from_millis(100)).await,
                    Some(Ok((stream,_))) => {
                        let service = service_fn(|request| self.handle(request));
                        let conn = http1::Builder::new().keep_alive(false)
                            .max_buf_size(32 * 1024)
                            .serve_connection(TokioIo::new(stream), service);
                        pending.push(timeout(Duration::from_secs(16), conn));
                    }
                },
                _ = pending.next(), if !pending.is_empty() => notify = true,
                _ = tokio::time::sleep_until(next), if notify => {
                    // A dropped connection with no request needs no repaint.
                    let count = self.log.lock().unwrap().total;
                    if announced != count {
                        announced = count;
                        wake();
                    }
                    notify = false;
                    next = tokio::time::Instant::now() + Duration::from_millis(100);
                },
            }
        }
    }

    async fn handle(&self, req: Request<Incoming>) -> Result<Reply, Infallible> {
        let started = Instant::now();
        let method = req.method().clone();
        let outcome = self.dispatch(req).await;
        let (status, body, route, allow) = match outcome {
            Ok(route) => (route.status, route.body.clone(), Some(route), None),
            Err(err) => (err.status, Bytes::from_static(err.body), None, err.allow),
        };
        let hit = Hit {
            id: route.map(|r| r.id.clone()).unwrap_or_default(),
            method: if routes::supported(method.as_str()) {
                method.to_string()
            } else {
                "OTHER".into()
            },
            path: route.map(|r| r.path.clone()).unwrap_or_default(),
            status,
            elapsed_ms: started.elapsed().as_millis() as u64,
            created: apikit_core::now(),
        };
        let mut log = self.log.lock().unwrap();
        log.total = log.total.saturating_add(1);
        if log.recent.len() == RECENT {
            log.recent.pop_back();
        }
        log.recent.push_front(hit);
        drop(log);
        let mut reply = Response::builder()
            .status(status)
            .header("Cache-Control", "no-store")
            .header("X-Content-Type-Options", "nosniff")
            .header("X-ApiKit-Mock", "1");
        if let Some(methods) = allow {
            reply = reply.header("Allow", methods);
        }
        let body = if matches!(status, 204 | 205 | 304) {
            Bytes::new()
        } else {
            reply = reply.header("Content-Type", "application/json; charset=utf-8");
            if method == Method::HEAD {
                reply = reply.header("Content-Length", body.len());
                Bytes::new()
            } else {
                body
            }
        };
        Ok(reply.body(Full::new(body)).expect("validated response"))
    }

    async fn dispatch(&self, req: Request<Incoming>) -> Result<&routes::Entry, Rejection> {
        let (parts, mut body) = req.into_parts();
        let mut hosts = parts.headers.get_all(HOST).iter();
        if hosts.next().is_none_or(|v| v != self.host.as_str())
            || hosts.next().is_some()
            || parts.uri.authority().is_some()
            || parts.uri.scheme().is_some()
        {
            return Err(Rejection::new(400, br#"{"error":"invalid local address"}"#));
        }
        if parts
            .headers
            .get_all(ORIGIN)
            .iter()
            .any(|v| v != self.origin.as_str())
            || parts
                .headers
                .get_all("sec-fetch-site")
                .iter()
                .any(|v| v != "same-origin" && v != "none")
        {
            return Err(Rejection::new(
                403,
                br#"{"error":"cross-origin request refused"}"#,
            ));
        }
        // Reject a known oversized upload before hyper sends 100 Continue.
        let too_large = || Rejection::new(413, br#"{"error":"request body too large"}"#);
        if body.size_hint().lower() > MAX_REQUEST as u64 {
            return Err(too_large());
        }
        // Discard chunks as they arrive. No request body or query is retained.
        let mut remaining = MAX_REQUEST;
        while let Some(frame) = body.frame().await {
            let Ok(frame) = frame else {
                return Err(Rejection::new(400, br#"{"error":"incomplete request"}"#));
            };
            if let Some(chunk) = frame.data_ref() {
                remaining = remaining.checked_sub(chunk.len()).ok_or_else(too_large)?;
            }
        }
        let route = self.table.find(parts.method.as_str(), parts.uri.path())?;
        drop(parts);
        drop(body);
        if route.delay_ms != 0 {
            sleep(Duration::from_millis(route.delay_ms)).await;
        }
        Ok(route)
    }
}

//! Observe the connector that reqwest actually uses. A separate probe would
//! warm the pool or measure a different host/proxy from the request.
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    future::Future,
    pin::Pin,
    task::{Context, Poll},
    time::{Duration, Instant},
};
use tower::{Layer, Service};

/// Monotonic timings in milliseconds. None means not performed or not
/// observable. Some(0) means the observed stage took less than one ms.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Timing {
    /// Time in the system resolver, part of connect_ms, not an extra phase.
    pub dns_ms: Option<u64>,
    /// New connection attempts across all hops, including DNS, proxy and TLS.
    pub connect_ms: Option<u64>,
    pub connections: u16,
    /// True for a successful chain serviced entirely by pooled connections.
    pub reused: Option<bool>,
    /// Elapsed until the first nonempty decoded body chunk, not a socket TTFB.
    pub first_byte_ms: Option<u64>,
    /// Time from the final headers until the download ended or was stopped.
    pub read_ms: Option<u64>,
    pub redirects: u8,
    /// Elapsed up to the start of the final hop (overlaps connection times).
    pub redirect_ms: u64,
}

#[derive(Clone, Copy, Default)]
struct Observed {
    dns: Option<Duration>,
    connect: Option<Duration>,
    started: u16,
    connected: u16,
}

// The client is shared between requests. Task-scoping each measurement keeps
// concurrent requests isolated even if they share a hostname or worker thread.
tokio::task_local! {
    static ACTIVE: Cell<Observed>;
}

pub(super) async fn track<F: Future>(future: F) -> F::Output {
    ACTIVE.scope(Cell::default(), future).await
}

pub(super) fn capture(timing: &mut Timing, received_response: bool) {
    let values = ACTIVE.with(Cell::get);
    timing.dns_ms = values.dns.map(|d| d.as_millis() as u64);
    timing.connect_ms = values.connect.map(|d| d.as_millis() as u64);
    timing.connections = values.connected;
    // A speculative connection may have lost a race with the pool. Avoid
    // claiming reuse or a new connection when completion wasn't observed.
    timing.reused =
        (received_response && values.started == values.connected).then_some(values.started == 0);
}

fn update(f: impl FnOnce(&mut Observed)) {
    // hyper may finish speculative connections in a detached task. Ignore
    // those, as they no longer sit on the active request's critical path.
    let _ = ACTIVE.try_with(|active| {
        let mut values = active.get();
        f(&mut values);
        active.set(values);
    });
}

pub(super) struct SystemResolver;

impl Resolve for SystemResolver {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let start = Instant::now();
            // Use the OS resolver, just like reqwest's default GAI resolver.
            // Leave port selection to hyper and preserve address ordering.
            let result = tokio::net::lookup_host((name.as_str().to_owned(), 0)).await;
            update(|m| *m.dns.get_or_insert(Duration::ZERO) += start.elapsed());
            let addresses: Addrs = Box::new(result?);
            Ok(addresses)
        })
    }
}

#[derive(Clone)]
pub(super) struct ConnectLayer;

impl<S> Layer<S> for ConnectLayer {
    type Service = Measured<S>;

    fn layer(&self, inner: S) -> Self::Service {
        Measured(inner)
    }
}

#[derive(Clone)]
pub(super) struct Measured<S>(S);

impl<S, R> Service<R> for Measured<S>
where
    S: Service<R>,
    S::Future: Send + 'static,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.0.poll_ready(cx)
    }

    fn call(&mut self, request: R) -> Self::Future {
        update(|m| m.started += 1);
        let start = Instant::now();
        let future = self.0.call(request);
        Box::pin(async move {
            let result = future.await;
            update(|m| {
                *m.connect.get_or_insert(Duration::ZERO) += start.elapsed();
                m.connected += u16::from(result.is_ok());
            });
            result
        })
    }
}

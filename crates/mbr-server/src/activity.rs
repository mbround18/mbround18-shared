//! [`Activity`]: how many requests a connection has open, so an idle one can be closed.
//!
//! hyper reports neither, and dropping a response body doesn't mean its data was sent: with
//! HTTP/2 flow control a finished body can wait a long time for the client. So the count is held
//! by the request, then its response body, then each piece of data until that is written out.

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use hyper::body::{Body as HttpBody, Buf, Bytes, Frame, Incoming, SizeHint};
use tokio::sync::watch;
use tower::ServiceExt as _;

/// The open requests of one connection.
pub(crate) struct Activity {
    open: Arc<watch::Sender<usize>>,
}

impl Activity {
    pub(crate) fn new() -> Self {
        Self {
            open: Arc::new(watch::Sender::new(0)),
        }
    }

    /// Resolves once no request has been open for `idle` without a break; never for `None`.
    pub(crate) fn idle_for(
        &self,
        idle: Option<Duration>,
    ) -> impl Future<Output = ()> + Send + use<> {
        let mut open = self.open.subscribe();
        async move {
            let Some(idle) = idle else {
                return std::future::pending().await;
            };
            loop {
                let is_idle = *open.borrow_and_update() == 0;
                tokio::select! {
                    biased;
                    // The sender may be gone once the connection is; the caller ends then.
                    changed = open.changed() => if changed.is_err() {
                        return std::future::pending().await;
                    },
                    () = tokio::time::sleep(idle), if is_idle => return,
                }
            }
        }
    }

    /// Run `req` through `router`, counting it as open until its response is written.
    pub(crate) fn call(
        &self,
        router: Router,
        req: http::Request<Incoming>,
    ) -> impl Future<Output = Result<http::Response<TrackedBody>, Infallible>> + Send + use<> {
        let open = OpenRequest::new(&self.open);
        async move {
            let response = router.oneshot(req).await?;
            Ok(response.map(|inner| TrackedBody { inner, open }))
        }
    }
}

/// Counts one request as open until every clone is dropped.
#[derive(Clone)]
struct OpenRequest {
    _count: Arc<Count>,
}

struct Count(Arc<watch::Sender<usize>>);

impl OpenRequest {
    fn new(open: &Arc<watch::Sender<usize>>) -> Self {
        open.send_modify(|n| *n += 1);
        Self {
            _count: Arc::new(Count(Arc::clone(open))),
        }
    }
}

impl Drop for Count {
    fn drop(&mut self) {
        self.0.send_modify(|n| *n -= 1);
    }
}

/// A response body whose data keeps its request open.
pub(crate) struct TrackedBody {
    inner: Body,
    open: OpenRequest,
}

impl HttpBody for TrackedBody {
    type Data = TrackedData;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        let frame = std::task::ready!(Pin::new(&mut self.inner).poll_frame(cx));
        Poll::Ready(frame.map(|result| {
            result.map(|frame| {
                frame.map_data(|bytes| TrackedData {
                    bytes,
                    _open: self.open.clone(),
                })
            })
        }))
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

/// Response data that keeps its request open until it is written.
pub(crate) struct TrackedData {
    bytes: Bytes,
    _open: OpenRequest,
}

impl Buf for TrackedData {
    fn remaining(&self) -> usize {
        self.bytes.remaining()
    }

    fn chunk(&self) -> &[u8] {
        self.bytes.chunk()
    }

    fn advance(&mut self, cnt: usize) {
        self.bytes.advance(cnt);
    }

    fn copy_to_bytes(&mut self, len: usize) -> Bytes {
        self.bytes.copy_to_bytes(len)
    }
}

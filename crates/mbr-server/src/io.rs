//! [`FirstByte`]: an I/O wrapper that records when the peer first sends data and holds the
//! connection's `max_connections` slot until the socket closes, also after an upgrade.
//!
//! hyper-util's `auto` builder sniffs the HTTP version before hyper's `header_read_timeout` is
//! armed, so a peer that connects and stays silent would hold a connection forever. `serve`
//! drops any connection whose first byte has not arrived within the header read timeout.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::OwnedSemaphorePermit;

pub(crate) struct FirstByte<I> {
    inner: I,
    seen: Arc<AtomicBool>,
    // Declared after `inner`, so the socket is closed before its slot is free.
    _slot: Option<OwnedSemaphorePermit>,
}

impl<I> FirstByte<I> {
    pub(crate) fn new(inner: I, slot: Option<OwnedSemaphorePermit>) -> (Self, Arc<AtomicBool>) {
        let seen = Arc::new(AtomicBool::new(false));
        (
            Self {
                inner,
                seen: Arc::clone(&seen),
                _slot: slot,
            },
            seen,
        )
    }
}

impl<I: AsyncRead + Unpin> AsyncRead for FirstByte<I> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let poll = Pin::new(&mut self.inner).poll_read(cx, buf);
        if matches!(poll, Poll::Ready(Ok(()))) && buf.filled().len() > before {
            self.seen.store(true, Ordering::Release);
        }
        poll
    }
}

impl<I: AsyncWrite + Unpin> AsyncWrite for FirstByte<I> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }
}

/// Resolves if `seen` is still false after `timeout`; otherwise never.
pub(crate) async fn silent_for(seen: Arc<AtomicBool>, timeout: std::time::Duration) {
    tokio::time::sleep(timeout).await;
    if !seen.load(Ordering::Acquire) {
        return;
    }
    std::future::pending::<()>().await;
}

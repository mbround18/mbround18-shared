//! [`Accept`]: the listener abstraction behind `serve`, and the accept-error back-off.

use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};

/// Something `serve` can accept connections from: plain TCP or a TLS listener.
///
/// The returned `SocketAddr` is the client address as the server should see it (the PROXY
/// protocol source address when that is active).
pub trait Accept: Send + 'static {
    /// The accepted connection.
    type Io: AsyncRead + AsyncWrite + Unpin + Send + 'static;

    /// Wait for the next connection.
    fn accept(&self) -> impl Future<Output = io::Result<(Self::Io, SocketAddr)>> + Send;

    /// The address this listener is bound to.
    ///
    /// # Errors
    /// When the OS cannot report the local address.
    fn local_addr(&self) -> io::Result<SocketAddr>;

    /// Whether connections are TLS-terminated here; only used for the `listening` log line.
    fn is_tls(&self) -> bool {
        false
    }
}

impl Accept for TcpListener {
    type Io = TcpStream;

    fn accept(&self) -> impl Future<Output = io::Result<(Self::Io, SocketAddr)>> + Send {
        Self::accept(self)
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        Self::local_addr(self)
    }
}

const INITIAL: Duration = Duration::from_millis(10);
const CAP: Duration = Duration::from_secs(1);

/// EMFILE / ENFILE on Linux and the BSDs.
const FD_LIMIT_ERRNOS: [i32; 2] = [23, 24];

/// Pure back-off state for accept-loop errors (research R1).
///
/// Per-connection failures (refused, aborted, reset) yield `None`: the loop continues
/// immediately. Anything else sleeps 10 ms, doubling to 1 s, until an accept succeeds.
#[derive(Debug)]
pub(crate) struct AcceptBackoff {
    next: Duration,
    /// Whether the current episode has already been reported with `warn!`.
    warned: bool,
}

impl AcceptBackoff {
    pub(crate) const fn new() -> Self {
        Self {
            next: INITIAL,
            warned: false,
        }
    }

    /// Whether `err` is a failure of one connection rather than of the listener.
    pub(crate) fn is_connection_error(err: &io::Error) -> bool {
        matches!(
            err.kind(),
            io::ErrorKind::ConnectionRefused
                | io::ErrorKind::ConnectionAborted
                | io::ErrorKind::ConnectionReset
        )
    }

    /// Whether `err` is EMFILE/ENFILE: the process or system is out of file descriptors.
    pub(crate) fn is_fd_limit(err: &io::Error) -> bool {
        err.raw_os_error()
            .is_some_and(|code| FD_LIMIT_ERRNOS.contains(&code))
    }

    /// How long to sleep before the next accept, or `None` to retry at once.
    pub(crate) fn on_error(&mut self, err: &io::Error) -> Option<Duration> {
        if Self::is_connection_error(err) {
            return None;
        }
        let delay = self.next;
        self.next = (self.next * 2).min(CAP);
        Some(delay)
    }

    /// Whether this error should be logged: once per back-off episode.
    pub(crate) const fn should_warn(&mut self) -> bool {
        if self.warned {
            false
        } else {
            self.warned = true;
            true
        }
    }

    /// A connection was accepted; the episode is over.
    pub(crate) const fn on_success(&mut self) {
        self.next = INITIAL;
        self.warned = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generic() -> io::Error {
        io::Error::other("boom")
    }

    #[test]
    fn delays_double_to_the_cap() {
        let mut b = AcceptBackoff::new();
        let ms: Vec<u64> = (0..9)
            .map(|_| {
                b.on_error(&generic())
                    .map_or(0, |d| d.as_millis().try_into().unwrap_or(0))
            })
            .collect();
        assert_eq!(ms, [10, 20, 40, 80, 160, 320, 640, 1000, 1000]);
    }

    #[test]
    fn connection_errors_continue_immediately() {
        let mut b = AcceptBackoff::new();
        for kind in [
            io::ErrorKind::ConnectionRefused,
            io::ErrorKind::ConnectionAborted,
            io::ErrorKind::ConnectionReset,
        ] {
            assert_eq!(b.on_error(&io::Error::from(kind)), None, "{kind:?}");
        }
        // They do not advance the schedule either.
        assert_eq!(b.on_error(&generic()), Some(INITIAL));
    }

    #[test]
    fn success_resets_the_schedule_and_the_warning() {
        let mut b = AcceptBackoff::new();
        b.on_error(&generic());
        b.on_error(&generic());
        assert!(b.should_warn());
        assert!(!b.should_warn());
        b.on_success();
        assert_eq!(b.on_error(&generic()), Some(INITIAL));
        assert!(b.should_warn());
    }

    #[test]
    fn fd_limit_is_detected_from_errno() {
        assert!(AcceptBackoff::is_fd_limit(&io::Error::from_raw_os_error(
            24
        )));
        assert!(AcceptBackoff::is_fd_limit(&io::Error::from_raw_os_error(
            23
        )));
        assert!(!AcceptBackoff::is_fd_limit(&io::Error::from_raw_os_error(
            13
        )));
        assert!(!AcceptBackoff::is_fd_limit(&generic()));
    }
}
